//! 职责：Plan-First 工作流状态机编排（读取、保存、审批、启动已批准计划、阶段验证与取消）。
//! 边界与依赖：归属 `crates/app`，协调 `store::SqliteStore`、`WorkspaceHost`、`BackgroundTaskTracker` 与 `AppContext::send_message`。
//! 核心不变量/约束：审批前强制只读 `Plan` 模式；Git 工作区审批必先成功落检查点（`WFL-002`/`WFL-003`）；已批准计划被篡改必回退待审（`CREAO-12`）。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Utc;
use core::guard::{evaluate_workspace_action, PermissionVerdict, WorkspaceAction};
use kernel::{
    AppError, AppResult, BackgroundTaskKind, BackgroundTaskStatus, EventSink, PermissionMode,
    RunStartedResponse, RunTraceEvent, SendMessageRequest, TerminalExecRequest, WorkflowStage,
    WorkflowState,
};
use uuid::Uuid;

use crate::wiring::AppContext;

fn push_unique(vec: &mut Vec<String>, item: String) {
    if !vec.iter().any(|x| x == &item) {
        vec.push(item);
    }
}

impl AppContext {
    pub fn get_workflow_state(&self, conversation_id: &str) -> AppResult<WorkflowState> {
        let _conv = self.store.get_conversation(conversation_id)?;
        Ok(self
            .store
            .get_workflow_state(conversation_id)?
            .unwrap_or_else(|| WorkflowState {
                conversation_id: conversation_id.to_string(),
                stage: WorkflowStage::Plan,
                ..Default::default()
            }))
    }

    pub fn save_workflow_plan(&self, mut state: WorkflowState) -> AppResult<WorkflowState> {
        let conv = self.store.get_conversation(&state.conversation_id)?;
        state.summary = state.summary.trim().to_string();
        for step in &mut state.steps {
            step.title = step.title.trim().to_string();
            step.verify_cmd = step
                .verify_cmd
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }
        state.steps.retain(|s| !s.title.is_empty());

        if matches!(
            state.stage,
            WorkflowStage::Execute | WorkflowStage::Dispatched | WorkflowStage::Verify
        ) {
            let previous = self.get_workflow_state(&state.conversation_id)?;
            let steps_changed = previous.steps.len() != state.steps.len()
                || previous.steps.iter().zip(&state.steps).any(|(a, b)| {
                    a.id != b.id
                        || a.title != b.title
                        || a.verify_cmd != b.verify_cmd
                        || (previous.stage == WorkflowStage::Execute && a.done != b.done)
                });
            if previous.stage != state.stage || previous.summary != state.summary || steps_changed {
                state.stage = WorkflowStage::AwaitingApproval;
            }
        }

        if matches!(
            state.stage,
            WorkflowStage::Plan | WorkflowStage::AwaitingApproval
        ) {
            if conv.permission_mode != PermissionMode::Plan {
                if let Err(err) = self
                    .store
                    .update_conversation_permission(&conv.id, PermissionMode::Plan)
                {
                    tracing::warn!(code = "WFL-001", conversation_id = %conv.id, error = %err, "Failed to align conversation to Plan permission mode");
                }
            }
            if state.stage == WorkflowStage::Plan && !state.steps.is_empty() {
                state.stage = WorkflowStage::AwaitingApproval;
            }
        }
        let saved = self.store.save_workflow_state(&state)?;
        self.sync_workflow_background_task(&saved, self.broadcast_sink().as_ref());
        Ok(saved)
    }

    pub async fn approve_workflow_plan(
        &self,
        conversation_id: &str,
        expected_updated_at: Option<&str>,
    ) -> AppResult<WorkflowState> {
        let conv = self.store.get_conversation(conversation_id)?;
        let state = self.get_workflow_state(conversation_id)?;
        if !matches!(
            state.stage,
            WorkflowStage::Plan | WorkflowStage::AwaitingApproval
        ) {
            return Err(AppError::InvalidInput(format!(
                "Cannot approve workflow in stage '{:?}'",
                state.stage
            )));
        }
        if expected_updated_at.is_some_and(|revision| revision != state.updated_at) {
            return Err(AppError::InvalidInput(
                "This plan changed. Refresh it and review it again.".to_string(),
            ));
        }
        if state.summary.trim().is_empty() && state.steps.is_empty() {
            return Err(AppError::InvalidInput(
                "Add a summary or steps before approving the plan.".to_string(),
            ));
        }

        if let Some(root) = conv
            .worktree_path
            .as_deref()
            .or(conv.workspace_root.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(host) = &self.workspace_host {
                let workspace_root = conv.workspace_root.as_deref().unwrap_or(root);
                let status = host
                    .inspect_workspace(workspace_root, conv.worktree_path.as_deref())
                    .await
                    .map_err(|err| {
                        tracing::warn!(code = "WFL-003", conversation_id, error = %err, "Workspace inspect before workflow checkpoint failed");
                        AppError::coded(
                            "WFL-003",
                            kernel::ErrorClass::Transient,
                            format!("Cannot approve workflow plan: workspace inspection failed before Git checkpoint: {err}"),
                        )
                    })?;
                if status.is_git_repo {
                    let suffix: String = if state.summary.trim().is_empty() {
                        "approved".to_string()
                    } else {
                        state.summary.trim().chars().take(40).collect()
                    };
                    self.create_checkpoint(conversation_id, &format!("workflow:approve:{suffix}"))
                        .await
                        .map_err(|err| {
                            tracing::warn!(code = "WFL-002", conversation_id, error = %err, "Pre-execution Git checkpoint failed");
                            AppError::coded(
                                "WFL-002",
                                kernel::ErrorClass::Transient,
                                format!("Cannot approve workflow plan: pre-execution Git checkpoint failed: {err}"),
                            )
                        })?;
                }
            } else if Path::new(root).join(".git").exists() {
                return Err(AppError::coded(
                    "WFL-002",
                    kernel::ErrorClass::Transient,
                    "Cannot approve workflow plan: workspace host unavailable for pre-execution Git checkpoint.",
                ));
            }
        }

        let saved = self
            .store
            .transition_reviewed_workflow(&state, WorkflowStage::Execute)?;
        if conv.permission_mode == PermissionMode::Plan {
            let cfg = self.store.get_config()?;
            if cfg.default_permission_mode == PermissionMode::Yolo {
                if let Err(err) = self
                    .set_conversation_permission(conversation_id, PermissionMode::Yolo)
                    .await
                {
                    tracing::warn!(code = "PRM-020", conversation_id, error = %err, "YOLO preconditions unmet during plan approval; activating Collaborate mode instead");
                    let _updated = self.store.update_conversation_permission(
                        conversation_id,
                        PermissionMode::Collaborate,
                    )?;
                }
            } else {
                let _updated = self
                    .store
                    .update_conversation_permission(conversation_id, PermissionMode::Collaborate)?;
            }
        }

        self.sync_workflow_background_task(&saved, self.broadcast_sink().as_ref());
        if let Err(err) = self.store.append_run_trace(&RunTraceEvent {
            run_id: format!("wf-{}", Uuid::new_v4().simple()),
            parent_run_id: None,
            conversation_id: conversation_id.to_string(),
            seq: 0,
            ts: Utc::now().to_rfc3339(),
            phase: "executing_tool".to_string(),
            turn: 0,
            attempt: 0,
            step: 0,
            role: Some("user".to_string()),
            event: "workflow_approved".to_string(),
            error_code: None,
            summary: format!("Approved plan with {} steps", saved.steps.len()),
        }) {
            tracing::warn!(code = "TRC-004", error = %err, "Failed to record workflow_approved trace");
        }
        self.pi.prewarm_conversation(conversation_id).await;
        Ok(saved)
    }

    pub async fn advance_workflow_stage_async(
        &self,
        conversation_id: &str,
        stage: WorkflowStage,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<WorkflowState> {
        let conv = self.store.get_conversation(conversation_id)?;
        let mut state = self.get_workflow_state(conversation_id)?;

        match stage {
            WorkflowStage::Plan => {
                if conv.permission_mode != PermissionMode::Plan {
                    let _updated = self
                        .store
                        .update_conversation_permission(conversation_id, PermissionMode::Plan)?;
                }
                state.stage = WorkflowStage::Plan;
            }
            WorkflowStage::AwaitingApproval => state.stage = WorkflowStage::AwaitingApproval,
            WorkflowStage::Execute => {
                if matches!(
                    state.stage,
                    WorkflowStage::Plan | WorkflowStage::AwaitingApproval
                ) {
                    return self.approve_workflow_plan(conversation_id, None).await;
                }
                if state.stage != WorkflowStage::Execute {
                    return Err(AppError::InvalidInput(
                        "Submit the plan for review again before it can run.".to_string(),
                    ));
                }
            }
            WorkflowStage::Dispatched => {
                return Err(AppError::InvalidInput(
                    "Use Run approved plan to start the plan.".to_string(),
                ));
            }
            WorkflowStage::Verify => {
                if state.stage == WorkflowStage::Cancelled {
                    return Err(AppError::InvalidInput(
                        "Cannot verify a cancelled workflow".to_string(),
                    ));
                }
                state.stage = WorkflowStage::Verify;
                let saved_entering = self.store.save_workflow_state(&state)?;
                self.sync_workflow_background_task(&saved_entering, sink.as_ref());

                let cfg = self.store.get_config()?;
                let active_cwd = conv
                    .worktree_path
                    .as_deref()
                    .or(conv.workspace_root.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| {
                        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
                    });
                for step in &mut state.steps {
                    let Some(cmd) = step.verify_cmd.clone() else {
                        continue;
                    };
                    let session_prefixes =
                        self.approval_gate.session_allowed_prefixes(conversation_id);
                    match evaluate_workspace_action(
                        &active_cwd,
                        conv.permission_mode,
                        &cfg,
                        &session_prefixes,
                        WorkspaceAction::ExecCommand { command: &cmd },
                    ) {
                        PermissionVerdict::Allow | PermissionVerdict::Ask { .. } => {
                            let req = TerminalExecRequest {
                                exec_id: None,
                                conversation_id: Some(conversation_id.to_string()),
                                cwd: Some(active_cwd.to_string_lossy().to_string()),
                                command: cmd.clone(),
                                timeout_secs: Some(120),
                            };
                            match self.execute_terminal_command(req, Arc::clone(&sink)).await {
                                Ok(res) if res.exit_code == 0 => {
                                    step.done = true;
                                    push_unique(
                                        &mut state.verified_commands,
                                        format!("{cmd} (exit=0)"),
                                    );
                                }
                                Ok(res) => {
                                    step.done = false;
                                    push_unique(
                                        &mut state.grounding_warnings,
                                        format!(
                                            "Verification command '{cmd}' failed with exit code {}",
                                            res.exit_code
                                        ),
                                    );
                                }
                                Err(err) => {
                                    step.done = false;
                                    push_unique(
                                        &mut state.grounding_warnings,
                                        format!("Verification command '{cmd}' error: {err}"),
                                    );
                                }
                            }
                        }
                        PermissionVerdict::Deny { reason, .. } => {
                            push_unique(
                                &mut state.grounding_warnings,
                                format!("Verification command '{cmd}' blocked by policy: {reason}"),
                            );
                        }
                    }
                }
            }
            WorkflowStage::Completed => {
                if state.stage == WorkflowStage::Cancelled {
                    return Err(AppError::InvalidInput(
                        "Cannot complete a cancelled workflow".to_string(),
                    ));
                }
                state.stage = WorkflowStage::Completed;
            }
            WorkflowStage::Cancelled => {
                state.stage = WorkflowStage::Cancelled;
                self.cancel_active_tasks_for_conversation(conversation_id, sink.as_ref())
                    .await;
            }
        }

        let saved = self.store.save_workflow_state(&state)?;
        self.sync_workflow_background_task(&saved, sink.as_ref());
        Ok(saved)
    }

    pub fn run_approved_workflow(
        &self,
        conversation_id: &str,
        expected_updated_at: &str,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunStartedResponse> {
        let plan = self.get_workflow_state(conversation_id)?;
        if plan.stage != WorkflowStage::Execute || plan.updated_at != expected_updated_at {
            return Err(AppError::InvalidInput(
                "Review the current plan and approve it before running it.".to_string(),
            ));
        }
        let reply_active = self.pi.is_conversation_active(conversation_id)
            || self.list_background_tasks()?.iter().any(|task| {
                task.conversation_id.as_deref() == Some(conversation_id)
                    && task.kind == BackgroundTaskKind::AgentRun
                    && matches!(
                        task.status,
                        BackgroundTaskStatus::Queued
                            | BackgroundTaskStatus::Running
                            | BackgroundTaskStatus::AwaitingApproval
                    )
            });
        if reply_active {
            return Err(AppError::InvalidInput(
                "Stop the active reply in this chat or wait for it to finish first.".to_string(),
            ));
        }
        let remaining: Vec<String> = plan
            .steps
            .iter()
            .filter(|step| !step.done)
            .enumerate()
            .map(|(i, step)| format!("{}. {}", i + 1, step.title))
            .collect();
        if remaining.is_empty() && (!plan.steps.is_empty() || plan.summary.trim().is_empty()) {
            return Err(AppError::InvalidInput(
                "The approved plan has no unfinished work.".to_string(),
            ));
        }
        let content = [plan.summary.trim().to_string(), remaining.join("\n")]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        let dispatched = self
            .store
            .transition_reviewed_workflow(&plan, WorkflowStage::Dispatched)?;
        let request = SendMessageRequest {
            conversation_id: conversation_id.to_string(),
            parent_id: None,
            content,
            model: None,
            skill_id: None,
            attachments: Vec::new(),
            enable_thinking: false,
            enable_browser: false,
            reasoning_effort: None,
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
        };
        match self.send_message(request, Arc::clone(&sink)) {
            Ok(started) => {
                self.sync_workflow_background_task(&dispatched, sink.as_ref());
                Ok(started)
            }
            Err(err) => {
                tracing::warn!(code = "WFL-012", conversation_id, error = %err, "Approved plan run did not start; plan returned to approved");
                let restored = self
                    .store
                    .transition_reviewed_workflow(&dispatched, WorkflowStage::Execute)?;
                self.sync_workflow_background_task(&restored, sink.as_ref());
                Err(err)
            }
        }
    }
}

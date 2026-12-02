//! Plan-first workflow commands: read and save a conversation's workflow plan, approve it, and
//! advance it through its stages, keeping the workflow's background task entry in step.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Utc;
use uuid::Uuid;

use core::guard::{evaluate_workspace_action, PermissionVerdict, WorkspaceAction};
use kernel::{
    AppError, AppResult, EventSink, PermissionMode, RunTraceEvent, TerminalExecRequest,
    WorkflowStage, WorkflowState,
};

use crate::wiring::AppContext;

impl AppContext {
    pub fn get_workflow_state(&self, conversation_id: &str) -> AppResult<WorkflowState> {
        let _conv = self.store.get_conversation(conversation_id)?;
        match self.store.get_workflow_state(conversation_id)? {
            Some(state) => Ok(state),
            None => Ok(WorkflowState {
                conversation_id: conversation_id.to_string(),
                stage: WorkflowStage::Plan,
                ..Default::default()
            }),
        }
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
                .map(ToString::to_string);
        }
        state.steps.retain(|s| !s.title.is_empty());

        // Plan-First discipline: while in `Plan` or `AwaitingApproval` (before human sign-off),
        // always align the conversation to read-only `PermissionMode::Plan`; once structured
        // steps are present in `Plan`, advance to `AwaitingApproval`.
        if matches!(
            state.stage,
            WorkflowStage::Plan | WorkflowStage::AwaitingApproval
        ) {
            if conv.permission_mode != PermissionMode::Plan {
                if let Err(err) = self
                    .store
                    .update_conversation_permission(&conv.id, PermissionMode::Plan)
                {
                    tracing::warn!(
                        code = "WFL-001",
                        conversation_id = %conv.id,
                        error = %err,
                        "Failed to align conversation to Plan permission mode"
                    );
                }
            }
            if state.stage == WorkflowStage::Plan && !state.steps.is_empty() {
                state.stage = WorkflowStage::AwaitingApproval;
            }
        }
        let saved = self.store.save_workflow_state(&state)?;
        let sink = self.broadcast_sink();
        self.sync_workflow_background_task(&saved, sink.as_ref());
        Ok(saved)
    }

    pub async fn approve_workflow_plan(&self, conversation_id: &str) -> AppResult<WorkflowState> {
        let conv = self.store.get_conversation(conversation_id)?;
        let mut state = self.get_workflow_state(conversation_id)?;
        if !matches!(
            state.stage,
            WorkflowStage::Plan | WorkflowStage::AwaitingApproval
        ) {
            return Err(AppError::InvalidInput(format!(
                "Cannot approve workflow in stage '{:?}'",
                state.stage
            )));
        }

        // Hard Checkpoint Gate (M5 / M20 §2): in a Git workspace, pre-execution checkpoint MUST
        // succeed. Any workspace inspection or checkpoint failure returns `Err` immediately and
        // NEVER upgrades `PermissionMode` or enters `WorkflowStage::Execute`.
        let active_dir = conv
            .worktree_path
            .as_deref()
            .or(conv.workspace_root.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(root) = active_dir {
            if let Some(host) = &self.workspace_host {
                let workspace_root = match conv.workspace_root.as_deref() {
                    Some(r) => r,
                    None => root,
                };
                let status = match host
                    .inspect_workspace(workspace_root, conv.worktree_path.as_deref())
                    .await
                {
                    Ok(status) => status,
                    Err(err) => {
                        tracing::warn!(
                            code = "WFL-003",
                            conversation_id,
                            error = %err,
                            "Workspace inspect before workflow checkpoint failed; blocking plan approval"
                        );
                        return Err(AppError::coded(
                            "WFL-003",
                            kernel::ErrorClass::Transient,
                            format!(
                                "Cannot approve workflow plan: workspace inspection failed before Git checkpoint: {err}"
                            ),
                        ));
                    }
                };
                if status.is_git_repo {
                    let label_suffix: String = if state.summary.trim().is_empty() {
                        "approved".to_string()
                    } else {
                        state.summary.trim().chars().take(40).collect()
                    };
                    if let Err(err) = self
                        .create_checkpoint(
                            conversation_id,
                            &format!("workflow:approve:{label_suffix}"),
                        )
                        .await
                    {
                        tracing::warn!(
                            code = "WFL-002",
                            conversation_id,
                            error = %err,
                            "Pre-execution Git checkpoint failed; blocking plan approval"
                        );
                        return Err(AppError::coded(
                            "WFL-002",
                            kernel::ErrorClass::Transient,
                            format!(
                                "Cannot approve workflow plan: pre-execution Git checkpoint failed: {err}"
                            ),
                        ));
                    }
                }
            } else if Path::new(root).join(".git").exists() {
                return Err(AppError::coded(
                    "WFL-002",
                    kernel::ErrorClass::Transient,
                    "Cannot approve workflow plan: workspace host unavailable for pre-execution Git checkpoint.",
                ));
            }
        }

        // Upgrade read-only `Plan` mode back to user's configured execution mode upon approval.
        if conv.permission_mode == PermissionMode::Plan {
            let cfg = self.store.get_config()?;
            let target_mode = if cfg.default_permission_mode == PermissionMode::Plan {
                PermissionMode::Collaborate
            } else {
                cfg.default_permission_mode
            };
            match target_mode {
                PermissionMode::Yolo => {
                    if let Err(err) = self
                        .set_conversation_permission(conversation_id, PermissionMode::Yolo)
                        .await
                    {
                        tracing::warn!(
                            code = "PRM-020",
                            conversation_id,
                            error = %err,
                            "YOLO preconditions unmet during plan approval; activating Collaborate mode instead"
                        );
                        let _updated_conv = self.store.update_conversation_permission(
                            conversation_id,
                            PermissionMode::Collaborate,
                        )?;
                    }
                }
                PermissionMode::Collaborate | PermissionMode::Plan => {
                    let _updated_conv = self.store.update_conversation_permission(
                        conversation_id,
                        PermissionMode::Collaborate,
                    )?;
                }
            }
        }

        state.stage = WorkflowStage::Execute;
        let saved = self.store.save_workflow_state(&state)?;
        let sink = self.broadcast_sink();
        self.sync_workflow_background_task(&saved, sink.as_ref());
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
            WorkflowStage::AwaitingApproval => {
                state.stage = WorkflowStage::AwaitingApproval;
            }
            WorkflowStage::Execute => {
                if matches!(
                    state.stage,
                    WorkflowStage::Plan | WorkflowStage::AwaitingApproval
                ) {
                    return self.approve_workflow_plan(conversation_id).await;
                }
                state.stage = WorkflowStage::Execute;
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

                // Run each step's optional `verify_cmd` via governed workspace terminal when permitted.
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
                    let verdict = evaluate_workspace_action(
                        &active_cwd,
                        conv.permission_mode,
                        &cfg,
                        &session_prefixes,
                        WorkspaceAction::ExecCommand { command: &cmd },
                    );
                    match verdict {
                        PermissionVerdict::Allow | PermissionVerdict::Ask { .. } => {
                            // `execute_terminal_command` enforces the exact same sandbox policy
                            // and routes `PermissionVerdict::Ask` through `AskGate::ask_and_wait`
                            // (including `AllowSessionPrefix` support).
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
                                    let receipt = format!("{cmd} (exit=0)");
                                    if !state.verified_commands.iter().any(|c| c == &receipt) {
                                        state.verified_commands.push(receipt);
                                    }
                                }
                                Ok(res) => {
                                    step.done = false;
                                    let warn = format!(
                                        "Verification command '{cmd}' failed with exit code {}",
                                        res.exit_code
                                    );
                                    if !state.grounding_warnings.iter().any(|w| w == &warn) {
                                        state.grounding_warnings.push(warn);
                                    }
                                }
                                Err(err) => {
                                    step.done = false;
                                    let warn = format!("Verification command '{cmd}' error: {err}");
                                    if !state.grounding_warnings.iter().any(|w| w == &warn) {
                                        state.grounding_warnings.push(warn);
                                    }
                                }
                            }
                        }
                        PermissionVerdict::Deny { reason, .. } => {
                            let warn =
                                format!("Verification command '{cmd}' blocked by policy: {reason}");
                            if !state.grounding_warnings.iter().any(|w| w == &warn) {
                                state.grounding_warnings.push(warn);
                            }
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
}

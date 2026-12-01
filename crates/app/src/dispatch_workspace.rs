//! Round 3 v0.4.0 command dispatch:
//! Project Workspace / Git Worktree / Checkpoints, Per-Conversation Permission Modes,
//! Managed Local Terminal (governed by 4-tier PermissionMode + prefix policy + AskGate),
//! External CLI Probes, Plan-First Workflows, and Background Tasks.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Utc;
use tokio::sync::watch;
use uuid::Uuid;

use core::guard::{
    evaluate_workspace_action, resolve_terminal_cwd, AskOutcome, PermissionVerdict,
    WorkspaceAction,
};
use core::run::hooks::{approve_workspace_hooks_for_dir, list_workspace_hooks_for_dir};
use kernel::{
    AppError, AppResult, AskRequest, AskKind, BackgroundTaskKind, BackgroundTaskStatus,
    Conversation, ErrorClass, EventSink, GitCheckpoint, RunEvent,
    StoredOutput, PermissionMode, RiskCategory, RuleLayer, RunTraceEvent, SandboxAvailability,
    TerminalExecRequest, TerminalExecResult, TerminalSandboxPolicy, TerminalStreamChunkPayload,
    WorkflowStage, WorkflowState, WorkspaceHookSummary, WorkspaceHost, WorkspaceStatus,
    DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};

use crate::wiring::AppContext;

type TerminalChunkCallback = Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>;

impl AppContext {
    fn require_workspace_host(&self) -> AppResult<&Arc<dyn WorkspaceHost>> {
        self.workspace_host.as_ref().ok_or_else(|| {
            AppError::coded(
                "WKS-010",
                ErrorClass::UserFixable,
                "WorkspaceHost driver is not attached to this runtime",
            )
        })
    }

    fn active_workspace_dir(conv: &Conversation) -> AppResult<String> {
        conv.worktree_path
            .clone()
            .or_else(|| conv.workspace_root.clone())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                AppError::InvalidInput("No workspace bound to this conversation".to_string())
            })
    }

    pub fn bind_workspace(
        &self,
        conversation_id: &str,
        workspace_root: Option<&str>,
    ) -> AppResult<Conversation> {
        let normalized = workspace_root.map(str::trim).filter(|s| !s.is_empty());
        if let Some(path) = normalized {
            let p = Path::new(path);
            if !p.exists() || !p.is_dir() {
                return Err(AppError::InvalidInput(format!(
                    "Workspace path does not exist or is not a directory: {path}"
                )));
            }
        }
        let updated = self
            .store
            .update_conversation_workspace(conversation_id, normalized, None, None)?;
        tracing::info!(
            module = "WKS",
            code = "WKS-001",
            conversation_id,
            workspace_root = updated.workspace_root.as_deref().unwrap_or(""),
            "Updated conversation workspace binding"
        );
        Ok(updated)
    }

    pub async fn get_workspace_status(&self, conversation_id: &str) -> AppResult<WorkspaceStatus> {
        let conv = self.store.get_conversation(conversation_id)?;
        let checkpoints = self.store.list_git_checkpoints(conversation_id)?;
        let Some(root_path) = conv.workspace_root else {
            return Ok(WorkspaceStatus {
                root_path: String::new(),
                worktree_path: None,
                branch: None,
                is_git_repo: false,
                dirty_count: 0,
                changed_files: Vec::new(),
                context_files: Vec::new(),
                checkpoints,
            });
        };

        if let Some(host) = &self.workspace_host {
            let mut status = host
                .inspect_workspace(&root_path, conv.worktree_path.as_deref())
                .await?;
            status.checkpoints = checkpoints;
            return Ok(status);
        }

        let active_dir = conv.worktree_path.as_deref().unwrap_or(&root_path);
        let active_path = Path::new(active_dir);
        let is_git_repo = active_path.join(".git").exists();
        let mut context_files = Vec::new();
        for name in ["CLAUDE.md", "AGENTS.md", "README.md"] {
            if active_path.join(name).is_file() {
                context_files.push(name.to_string());
            }
        }
        Ok(WorkspaceStatus {
            root_path,
            worktree_path: conv.worktree_path,
            branch: conv.worktree_branch,
            is_git_repo,
            dirty_count: 0,
            changed_files: Vec::new(),
            context_files,
            checkpoints,
        })
    }

    pub async fn create_git_worktree(
        &self,
        conversation_id: &str,
        branch_name: &str,
    ) -> AppResult<Conversation> {
        let conv = self.store.get_conversation(conversation_id)?;
        let root_path = conv.workspace_root.as_deref().ok_or_else(|| {
            AppError::InvalidInput("Bind a workspace before creating a Git worktree".to_string())
        })?;
        let trimmed_branch = branch_name.trim();
        if trimmed_branch.is_empty() {
            return Err(AppError::InvalidInput(
                "Branch name cannot be empty".to_string(),
            ));
        }
        let host = self.require_workspace_host()?;
        let (wt_path, created_branch) = host.create_worktree(root_path, trimmed_branch).await?;
        let updated = self.store.update_conversation_workspace(
            conversation_id,
            Some(root_path),
            Some(&wt_path),
            Some(&created_branch),
        )?;
        tracing::info!(
            module = "WKS",
            code = "WKS-002",
            conversation_id,
            worktree_path = %wt_path,
            branch = %created_branch,
            "Created isolated Git worktree for conversation"
        );
        Ok(updated)
    }

    pub async fn get_git_diff(&self, conversation_id: &str) -> AppResult<String> {
        let conv = self.store.get_conversation(conversation_id)?;
        let active_cwd = Self::active_workspace_dir(&conv)?;
        if let Some(host) = &self.workspace_host {
            return host.git_diff(&active_cwd).await;
        }
        Ok(String::new())
    }

    pub async fn create_checkpoint(
        &self,
        conversation_id: &str,
        label: &str,
    ) -> AppResult<GitCheckpoint> {
        let conv = self.store.get_conversation(conversation_id)?;
        let active_cwd = Self::active_workspace_dir(&conv)?;
        let cp = if let Some(host) = &self.workspace_host {
            host.create_checkpoint(conversation_id, &active_cwd, label)
                .await?
        } else {
            GitCheckpoint {
                id: String::new(),
                conversation_id: conversation_id.to_string(),
                label: label.to_string(),
                snapshot_ref: "HEAD".to_string(),
                files_changed: 0,
                created_at: String::new(),
            }
        };
        self.store.save_git_checkpoint(&cp)
    }

    pub async fn rollback_checkpoint(
        &self,
        conversation_id: &str,
        checkpoint_id: &str,
    ) -> AppResult<String> {
        let conv = self.store.get_conversation(conversation_id)?;
        let active_cwd = Self::active_workspace_dir(&conv)?;
        let checkpoints = self.store.list_git_checkpoints(conversation_id)?;
        let cp = checkpoints
            .into_iter()
            .find(|c| c.id == checkpoint_id)
            .ok_or_else(|| AppError::NotFound(format!("Checkpoint not found: {checkpoint_id}")))?;
        if let Some(host) = &self.workspace_host {
            return host.rollback_checkpoint(&active_cwd, &cp.snapshot_ref).await;
        }
        Ok(format!(
            "Checkpoint '{}' ({}) verified (WorkspaceHost driver not attached)",
            cp.label, cp.snapshot_ref
        ))
    }

    pub async fn set_conversation_permission(
        &self,
        conversation_id: &str,
        mode: PermissionMode,
    ) -> AppResult<Conversation> {
        if mode == PermissionMode::Yolo {
            let conv = self.store.get_conversation(conversation_id)?;
            let mut missing: Vec<String> = Vec::new();

            let bound_root = conv
                .workspace_root
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let wt_path = conv
                .worktree_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());

            let mut is_git_repo = false;
            match bound_root {
                None => {
                    missing.push("workspace not bound".to_string());
                    missing.push("workspace is not a git repository".to_string());
                }
                Some(root) => {
                    if let Some(host) = &self.workspace_host {
                        match host.inspect_workspace(root, wt_path).await {
                            Ok(status) => {
                                is_git_repo = status.is_git_repo;
                            }
                            Err(err) => {
                                tracing::warn!(
                                    module = "PRM",
                                    code = "PRM-020",
                                    conversation_id,
                                    error = %err,
                                    "Workspace inspection failed while checking YOLO preconditions"
                                );
                            }
                        }
                    } else {
                        is_git_repo = Path::new(root).join(".git").exists();
                    }
                    if !is_git_repo {
                        missing.push("workspace is not a git repository".to_string());
                    }
                }
            }

            let has_dedicated_worktree = match (bound_root, wt_path) {
                (Some(root), Some(wt)) => {
                    let root_p = Path::new(root);
                    let wt_p = Path::new(wt);
                    wt_p.exists() && wt_p != root_p
                }
                (None, None) | (None, Some(_)) | (Some(_), None) => false,
            };
            if !has_dedicated_worktree {
                missing.push("not switched to a dedicated git worktree".to_string());
            }

            if !missing.is_empty() {
                return Err(AppError::coded(
                    "PRM-020",
                    ErrorClass::UserFixable,
                    format!(
                        "Cannot enter YOLO mode: missing preconditions: {}",
                        missing.join("; ")
                    ),
                ));
            }

            let Some(host) = &self.workspace_host else {
                return Err(AppError::coded(
                    "PRM-020",
                    ErrorClass::UserFixable,
                    "Cannot enter YOLO mode: missing precondition: checkpoint creation failed (workspace host unavailable)",
                ));
            };
            let active_cwd = Self::active_workspace_dir(&conv)?;
            let cp = match host
                .create_checkpoint(conversation_id, &active_cwd, "yolo:enter")
                .await
            {
                Ok(cp) => cp,
                Err(err) => {
                    return Err(AppError::coded(
                        "PRM-020",
                        ErrorClass::UserFixable,
                        format!(
                            "Cannot enter YOLO mode: missing precondition: checkpoint creation failed: {err}"
                        ),
                    ));
                }
            };
            let _saved_cp = self.store.save_git_checkpoint(&cp)?;
        }

        let updated = self
            .store
            .update_conversation_permission(conversation_id, mode)?;
        tracing::info!(
            module = "PRM",
            code = "PRM-001",
            conversation_id,
            mode = ?mode,
            "Updated conversation permission mode"
        );
        Ok(updated)
    }

    pub async fn execute_terminal_command(
        &self,
        mut req: TerminalExecRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<TerminalExecResult> {
        let cmd = req.command.trim().to_string();
        if cmd.is_empty() {
            return Err(AppError::InvalidInput(
                "Terminal command cannot be empty".to_string(),
            ));
        }

        let config = self.store.get_config()?;
        let (conv_id_opt, mode, bound_root) = match req.conversation_id.as_deref() {
            Some(cid) if !cid.trim().is_empty() => {
                let conv = self.store.get_conversation(cid)?;
                let active_dir = conv
                    .worktree_path
                    .clone()
                    .or_else(|| conv.workspace_root.clone());
                (Some(conv.id), conv.permission_mode, active_dir)
            }
            _ => (None, config.default_permission_mode, None),
        };

        let effective_cwd: PathBuf =
            resolve_terminal_cwd(bound_root.as_deref().map(Path::new), req.cwd.as_deref())?
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

        let session_key = conv_id_opt.as_deref().unwrap_or("terminal");
        let session_prefixes = self.approval_gate.session_allowed_prefixes(session_key);

        let verdict = evaluate_workspace_action(
            &effective_cwd,
            mode,
            &config,
            &session_prefixes,
            WorkspaceAction::ExecCommand { command: &cmd },
        );

        let host = self.require_workspace_host()?;
        let (verdict, allow_unsandboxed_once) = match host.sandbox_availability() {
            SandboxAvailability::Available => (verdict, false),
            SandboxAvailability::Unavailable { reason } => {
                tracing::warn!(
                    module = "TRM",
                    code = "TRM-020",
                    conversation_id = session_key,
                    mode = ?mode,
                    reason = %reason,
                    "OS sandbox unavailable; requiring Ask confirmation for manual terminal command even in YOLO/auto mode"
                );
                let upgraded = match verdict {
                    deny @ PermissionVerdict::Deny { .. } => deny,
                    PermissionVerdict::Allow => PermissionVerdict::Ask {
                        reason: format!(
                            "OS sandbox is unavailable ({reason}); explicit confirmation is required for every command (including YOLO/auto mode)"
                        ),
                        suggested_prefix: None,
                        category: RiskCategory::HighRiskSsh,
                        rule_layer: RuleLayer::Fixed,
                        rule_id: "fixed.sandbox_unavailable".to_string(),
                    },
                    PermissionVerdict::Ask {
                        reason: existing,
                        category,
                        ..
                    } => PermissionVerdict::Ask {
                        reason: format!("OS sandbox is unavailable ({reason}); {existing}"),
                        suggested_prefix: None,
                        category,
                        rule_layer: RuleLayer::Fixed,
                        rule_id: "fixed.sandbox_unavailable".to_string(),
                    },
                };
                (upgraded, true)
            }
        };

        match verdict {
            PermissionVerdict::Allow => {}
            PermissionVerdict::Deny { code, reason, .. } => {
                return Err(AppError::coded(code, ErrorClass::UserFixable, reason));
            }
            PermissionVerdict::Ask {
                reason,
                suggested_prefix,
                category,
                rule_layer,
                rule_id,
            } => {
                let mut actions_preview = vec![format!("Run command: {cmd}")];
                if let Some(ref p) = suggested_prefix {
                    actions_preview.push(format!("session_prefix:{p}"));
                }
                let ask_req = AskRequest {
                    request_id: Uuid::new_v4().to_string(),
                    conversation_id: session_key.to_string(),
                    space_id: None,
                    kind: AskKind::GuardAction,
                    category,
                    summary: format!("Run terminal command: {cmd}"),
                    why_asked: reason,
                    rule_id: Some(rule_id),
                    rule_layer: Some(rule_layer),
                    matched_snippet: suggested_prefix,
                    merged_items: Vec::new(),
                    target_url: None,
                    actions_preview,
                    created_at: Utc::now().to_rfc3339(),
                };
                let (_tx, mut cancel_rx) = watch::channel(false);
                match self
                    .approval_gate
                    .ask_and_wait(None, ask_req, Some(&mut cancel_rx), sink.as_ref())
                    .await
                {
                    AskOutcome::Approved { .. } => {}
                    AskOutcome::Denied { error, .. } => return Err(error),
                    AskOutcome::Cancelled => {
                        return Err(AppError::Cancelled(
                            "Terminal command cancelled while awaiting approval".to_string(),
                        ))
                    }
                }
            }
        }

        let sandbox_workspace = match bound_root.as_deref() {
            Some(root) => PathBuf::from(root),
            None => effective_cwd.clone(),
        };
        let mut sandbox_policy = TerminalSandboxPolicy::for_workspace(
            Some(sandbox_workspace),
            Some(self.data_dir.clone()),
            mode == PermissionMode::Plan,
        );
        sandbox_policy.allow_unsandboxed_once = allow_unsandboxed_once;
        let exec_id = req
            .exec_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("term-{}", Uuid::new_v4().simple()));
        req.exec_id = Some(exec_id.clone());
        req.cwd = Some(effective_cwd.to_string_lossy().to_string());
        req.command = cmd.clone();

        let chunk_sink = Arc::clone(&sink);
        let chunk_exec_id = exec_id.clone();
        let chunk_conv_id = conv_id_opt.clone();
        let on_chunk: TerminalChunkCallback = Arc::new(move |stream, chunk| {
                chunk_sink.emit(RunEvent::TerminalStreamChunk(
                    TerminalStreamChunkPayload {
                        exec_id: chunk_exec_id.clone(),
                        conversation_id: chunk_conv_id.clone(),
                        stream: stream.to_string(),
                        chunk: chunk.to_string(),
                    },
                ));
            });

        let bg_task_id = format!("term:{exec_id}");
        let cmd_title: String = cmd.chars().take(72).collect();
        self.background_tracker.upsert_task(
            bg_task_id.clone(),
            BackgroundTaskKind::Terminal,
            format!("$ {cmd_title}"),
            BackgroundTaskStatus::Running,
            conv_id_opt.clone(),
            None,
            None,
            Some("running".to_string()),
            format!("Running in {}", effective_cwd.display()),
            true,
            Some(exec_id.clone()),
            None,
            sink.as_ref(),
        );

        let mut res = match host
            .exec_terminal_with_policy(&req, &sandbox_policy, Some(on_chunk))
            .await
        {
            Ok(result) => {
                let final_status = if result.exit_code == 0 {
                    BackgroundTaskStatus::Completed
                } else {
                    BackgroundTaskStatus::Failed
                };
                self.background_tracker.finish_task(
                    &bg_task_id,
                    final_status,
                    format!("exit={} ({}ms)", result.exit_code, result.duration_ms),
                    sink.as_ref(),
                );
                result
            }
            Err(err) => {
                let final_status = match err {
                    AppError::Cancelled(_) => BackgroundTaskStatus::Cancelled,
                    _ => BackgroundTaskStatus::Failed,
                };
                self.background_tracker.finish_task(
                    &bg_task_id,
                    final_status,
                    err.to_string(),
                    sink.as_ref(),
                );
                return Err(err);
            }
        };

        let combined_chars = res.stdout.chars().count() + res.stderr.chars().count();
        if res.stored_output_id.is_none() && combined_chars > DEFAULT_STORED_OUTPUT_INLINE_CHARS {
            let full = format!("STDOUT:\n{}\n\nSTDERR:\n{}", res.stdout, res.stderr);
            let preview: String = full.chars().take(DEFAULT_STORED_OUTPUT_INLINE_CHARS).collect();
            let ref_id = format!("ref_term_{}", Uuid::new_v4().simple());
            if let Ok(saved) = self.store.save_stored_output_for_conversation(
                conv_id_opt.as_deref(),
                &StoredOutput {
                    ref_id,
                    source: "terminal_exec".to_string(),
                    preview: preview.clone(),
                    content: full,
                    total_chars: combined_chars,
                    created_at: Utc::now().to_rfc3339(),
                },
            ) {
                res.stdout = preview;
                res.stored_output_id = Some(saved.ref_id);
            }
        }

        if let Err(err) = self
            .store
            .save_terminal_history(conv_id_opt.as_deref(), &res)
        {
            tracing::warn!(code = "STO-031", error = %err, "Failed to persist terminal history");
        }

        if let Err(err) = self.store.append_run_trace(&RunTraceEvent {
            run_id: exec_id,
            parent_run_id: None,
            conversation_id: conv_id_opt.unwrap_or_else(|| "terminal".to_string()),
            seq: 1,
            ts: Utc::now().to_rfc3339(),
            phase: "executing_tool".to_string(),
            turn: 0,
            attempt: 0,
            step: 0,
            role: Some("user".to_string()),
            event: "terminal_exec".to_string(),
            error_code: if res.exit_code == 0 {
                None
            } else {
                Some("TRM-001".to_string())
            },
            summary: format!("exit={} ms={} cmd={}", res.exit_code, res.duration_ms, cmd),
        }) {
            tracing::warn!(code = "TRC-003", error = %err, "Failed to append terminal run_trace");
        }

        Ok(res)
    }

    pub async fn cancel_terminal_command(&self, exec_id: &str) -> AppResult<bool> {
        if let Some(host) = &self.workspace_host {
            return host.cancel_terminal(exec_id).await;
        }
        Ok(false)
    }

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
                        let _updated_conv = self
                            .store
                            .update_conversation_permission(conversation_id, PermissionMode::Collaborate)?;
                    }
                }
                PermissionMode::Collaborate | PermissionMode::Plan => {
                    let _updated_conv = self
                        .store
                        .update_conversation_permission(conversation_id, PermissionMode::Collaborate)?;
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
            seq: 1,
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
                    let session_prefixes = self
                        .approval_gate
                        .session_allowed_prefixes(conversation_id);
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

    pub fn list_workspace_hooks(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<WorkspaceHookSummary>> {
        let conv = self.store.get_conversation(conversation_id)?;
        let active_dir = Self::active_workspace_dir(&conv)?;
        list_workspace_hooks_for_dir(
            self.store.as_ref(),
            Path::new(&active_dir),
            Some(self.data_dir.as_path()),
        )
    }

    pub fn approve_workspace_hooks(
        &self,
        conversation_id: &str,
        config_sha256: &str,
    ) -> AppResult<Vec<WorkspaceHookSummary>> {
        let conv = self.store.get_conversation(conversation_id)?;
        let active_dir = Self::active_workspace_dir(&conv)?;
        approve_workspace_hooks_for_dir(
            self.store.as_ref(),
            Path::new(&active_dir),
            Some(self.data_dir.as_path()),
            config_sha256,
        )
    }
}

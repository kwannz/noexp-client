//! 职责：本地工作区状态、Git worktree、检查点、权限模式切换与受控本地终端分发（`dispatch_workspace.rs`）。
//! 边界与依赖：归属 `crates/app`，协调 `WorkspaceHost`、`core::guard`、`AskGate`、`BackgroundTaskTracker` 与 `store::SqliteStore`。
//! 核心不变量/约束：本地进入 `Yolo` 强制校验独立 Git worktree 与安全检查点；远端继续走 SSH 档案与审批（`PRM-020`）；系统沙箱不可用时手动终端一律升级为 `Ask`。

use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use core::guard::mode_policy::{mode_allows, ModeCapability};
use core::guard::{
    evaluate_workspace_action, resolve_terminal_cwd, AskOutcome, PermissionVerdict, WorkspaceAction,
};
use core::tools::routed_task_id::RoutedTaskId;
use kernel::{
    AppError, AppResult, BackgroundTaskKind, BackgroundTaskStatus, Conversation, ErrorClass,
    EventSink, GitCheckpoint, PermissionMode, RiskCategory, RuleLayer, RunEvent,
    SandboxAvailability, StoredOutput, TerminalExecRequest, TerminalExecResult,
    TerminalSandboxPolicy, TerminalStreamChunkPayload, WorkspaceHost, WorkspaceStatus,
    DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};
use tokio::sync::watch;
use uuid::Uuid;

use crate::dispatch::guard_ask_request;
use crate::wiring::AppContext;

type TerminalChunkCallback = Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>;

impl AppContext {
    pub(crate) fn require_workspace_host(&self) -> AppResult<&Arc<dyn WorkspaceHost>> {
        self.workspace_host.as_ref().ok_or_else(|| {
            AppError::coded(
                "WKS-010",
                ErrorClass::UserFixable,
                "WorkspaceHost driver is not attached to this runtime",
            )
        })
    }

    pub(crate) fn active_workspace_dir(conv: &Conversation) -> AppResult<String> {
        conv.worktree_path
            .clone()
            .or_else(|| conv.workspace_root.clone())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| AppError::InvalidInput("No workspace bound to this conversation".into()))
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

        let active_dir = conv.worktree_path.as_deref().unwrap_or(root_path.as_str());
        core::guard::workspace_files::WorkspaceDirectory::open(
            Path::new(active_dir),
            conv.worktree_path.is_some(),
        )?;
        if let Some(host) = &self.workspace_host {
            let mut status = host
                .inspect_workspace(&root_path, conv.worktree_path.as_deref())
                .await?;
            status.checkpoints = checkpoints;
            return Ok(status);
        }

        let active_path = Path::new(active_dir);
        let is_git_repo = active_path.join(".git").exists();
        let context_files = ["CLAUDE.md", "AGENTS.md", "README.md"]
            .into_iter()
            .filter(|name| active_path.join(name).is_file())
            .map(str::to_string)
            .collect();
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
        let _identity = self.pi.begin_conversation_change(conversation_id)?;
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
        match self.store.update_conversation_workspace(
            conversation_id,
            Some(root_path),
            Some(&wt_path),
            Some(&created_branch),
        ) {
            Ok(updated) => {
                tracing::info!(module = "WKS", code = "WKS-002", conversation_id, worktree_path = %wt_path, branch = %created_branch, "Created isolated Git worktree for conversation");
                Ok(updated)
            }
            Err(binding_error) => {
                if let Err(cleanup_error) = host.remove_worktree(root_path, &wt_path, None).await {
                    tracing::error!(module = "WKS", worktree = %wt_path, error = %cleanup_error, "Could not remove newly created checkout after binding failed");
                    return Err(binding_error.with_cause(format!(
                        "Unbound checkout remains at {wt_path}: {cleanup_error}"
                    )));
                }
                Err(binding_error)
            }
        }
    }

    pub async fn create_checkpoint(
        &self,
        conversation_id: &str,
        label: &str,
    ) -> AppResult<GitCheckpoint> {
        let active_cwd =
            Self::active_workspace_dir(&self.store.get_conversation(conversation_id)?)?;
        let cp = match &self.workspace_host {
            Some(host) => {
                host.create_checkpoint(conversation_id, &active_cwd, label)
                    .await?
            }
            None => GitCheckpoint {
                id: String::new(),
                conversation_id: conversation_id.to_string(),
                label: label.to_string(),
                snapshot_ref: "HEAD".to_string(),
                files_changed: 0,
                created_at: String::new(),
            },
        };
        self.store.save_git_checkpoint(&cp)
    }

    pub async fn set_conversation_permission(
        &self,
        conversation_id: &str,
        mode: PermissionMode,
    ) -> AppResult<Conversation> {
        let conv = self.store.get_conversation(conversation_id)?;
        self.check_conversation_permission(&conv, mode).await?;

        let updated = self
            .store
            .update_conversation_permission(conversation_id, mode)?;
        tracing::info!(module = "PRM", code = "PRM-001", conversation_id, mode = ?mode, "Updated conversation permission mode");
        Ok(updated)
    }

    pub(crate) async fn check_conversation_permission(
        &self,
        conv: &Conversation,
        mode: PermissionMode,
    ) -> AppResult<()> {
        let conversation_id = conv.id.as_str();
        if mode == PermissionMode::Yolo && conv.ssh_profile_id.is_none() {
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
            let mut missing = Vec::new();
            match bound_root {
                None => {
                    missing.extend(["workspace not bound", "workspace is not a git repository"]);
                }
                Some(root) => {
                    let is_git = match &self.workspace_host {
                        Some(host) => host.inspect_workspace(root, wt_path).await.map_or_else(
                            |err| {
                                tracing::warn!(module = "PRM", code = "PRM-020", conversation_id, error = %err, "Workspace inspection failed while checking YOLO preconditions");
                                false
                            },
                            |st| st.is_git_repo,
                        ),
                        None => Path::new(root).join(".git").exists(),
                    };
                    if !is_git {
                        missing.push("workspace is not a git repository");
                    }
                }
            }
            if !matches!((bound_root, wt_path), (Some(r), Some(w)) if Path::new(w).exists() && Path::new(w) != Path::new(r))
            {
                missing.push("not switched to a dedicated git worktree");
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
            let active_cwd = Self::active_workspace_dir(conv)?;
            let cp = host
                .create_checkpoint(conversation_id, &active_cwd, "yolo:enter")
                .await
                .map_err(|err| {
                    AppError::coded(
                        "PRM-020",
                        ErrorClass::UserFixable,
                        format!("Cannot enter YOLO mode: missing precondition: checkpoint creation failed: {err}"),
                    )
                })?;
            let _saved = self.store.save_git_checkpoint(&cp)?;
        }

        Ok(())
    }

    pub async fn execute_terminal_command(
        &self,
        req: TerminalExecRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<TerminalExecResult> {
        self.execute_terminal_owned(req, None, sink).await
    }

    pub(crate) async fn execute_terminal(
        &self,
        mut req: TerminalExecRequest,
        size: Option<kernel::TerminalSize>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<TerminalExecResult> {
        let cmd = req.command.trim().to_string();
        if cmd.is_empty() {
            return Err(AppError::InvalidInput(
                "Terminal command cannot be empty".to_string(),
            ));
        }

        let config = self.store.get_config()?;
        let (conv_id_opt, mode, bound_root, was_bound) = match req.conversation_id.as_deref() {
            Some(cid) if !cid.trim().is_empty() => {
                let conv = self.store.get_conversation(cid)?;
                let target = self.workspace_target(&conv, None)?;
                let was_bound = conv.workspace_root.is_some();
                (Some(conv.id), conv.permission_mode, Some(target), was_bound)
            }
            _ => (None, config.default_permission_mode, None, false),
        };

        let effective_cwd = match (&bound_root, req.cwd.as_deref().map(str::trim)) {
            (Some(root), None | Some("") | Some(".")) => root.clone(),
            (Some(_), Some(_)) if !was_bound => {
                return Err(AppError::coded(
                    "GRD-034",
                    ErrorClass::UserFixable,
                    "A new workspace has no existing subdirectory for this command",
                ));
            }
            (root, requested) => match resolve_terminal_cwd(root.as_deref(), requested)? {
                Some(cwd) => cwd,
                None => std::env::current_dir()?,
            },
        };

        let _workspace_lease = self.pi.begin_terminal_workspace(
            bound_root.as_deref().unwrap_or(&effective_cwd),
            conv_id_opt.as_deref(),
        )?;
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
                tracing::warn!(module = "TRM", code = "TRM-020", conversation_id = session_key, mode = ?mode, reason = %reason, "OS sandbox unavailable; requiring Ask confirmation for manual terminal command");
                let upgraded = match verdict {
                    deny @ PermissionVerdict::Deny { .. } => deny,
                    PermissionVerdict::Allow => PermissionVerdict::Ask {
                        reason: format!("OS sandbox is unavailable ({reason}); explicit confirmation is required for every command (including YOLO/auto mode)"),
                        suggested_prefix: None,
                        category: RiskCategory::HighRiskSsh,
                        rule_layer: RuleLayer::Fixed,
                        rule_id: "fixed.sandbox_unavailable".to_string(),
                    },
                    PermissionVerdict::Ask { reason: existing, category, .. } => PermissionVerdict::Ask {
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

        let (status, stage) = match &verdict {
            PermissionVerdict::Deny { code, reason, .. } => {
                return Err(AppError::coded(
                    *code,
                    ErrorClass::UserFixable,
                    reason.clone(),
                ));
            }
            PermissionVerdict::Ask { .. } => {
                (BackgroundTaskStatus::AwaitingApproval, "awaiting_approval")
            }
            PermissionVerdict::Allow => (BackgroundTaskStatus::Running, "running"),
        };

        let exec_id = req
            .exec_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("term-{}", Uuid::new_v4().simple()));
        req.exec_id = Some(exec_id.clone());
        let mut sandbox_policy = TerminalSandboxPolicy::for_workspace(
            Some(bound_root.clone().unwrap_or_else(|| effective_cwd.clone())),
            Some(self.data_dir.clone()),
            !mode_allows(mode, ModeCapability::FileWrite),
        );
        sandbox_policy.allow_unsandboxed_once = allow_unsandboxed_once;
        req.cwd = Some(effective_cwd.to_string_lossy().to_string());
        req.command = cmd.clone();

        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        let bg_task_id = RoutedTaskId::Terminal(&exec_id).task_id();
        let cmd_title: String = cmd.chars().take(72).collect();
        self.background_tracker.upsert_task(
            bg_task_id.clone(),
            BackgroundTaskKind::Terminal,
            format!("$ {cmd_title}"),
            status,
            conv_id_opt.clone(),
            None,
            None,
            Some(stage.to_string()),
            if status == BackgroundTaskStatus::AwaitingApproval {
                "Waiting for command approval".into()
            } else {
                format!("Running in {}", effective_cwd.display())
            },
            true,
            Some(exec_id.clone()),
            Some(Arc::new(move || cancel_tx.send(true).is_ok())),
            sink.as_ref(),
        );

        if let PermissionVerdict::Ask {
            reason,
            suggested_prefix,
            category,
            rule_layer,
            rule_id,
        } = verdict
        {
            let mut actions_preview = vec![format!("Run command: {cmd}")];
            if let Some(ref p) = suggested_prefix {
                actions_preview.push(format!("session_prefix:{p}"));
            }
            let mut ask_req = guard_ask_request(
                session_key,
                category,
                format!("Run terminal command: {cmd}"),
                reason,
                rule_id,
                rule_layer,
                suggested_prefix,
                actions_preview,
            );
            if size.is_some() {
                ask_req.request_id = format!("pty:{}", ask_req.request_id);
            }
            let request_id = ask_req.request_id.clone();
            let failure = match self
                .approval_gate
                .ask_and_wait(None, ask_req, Some(&mut cancel_rx), sink.as_ref())
                .await
            {
                AskOutcome::Approved { .. } => None,
                AskOutcome::Denied { error, .. } => Some((BackgroundTaskStatus::Failed, error)),
                AskOutcome::Cancelled => {
                    let note = "Terminal command cancelled while awaiting approval";
                    sink.emit(RunEvent::AskResolved(kernel::AskResolvedPayload {
                        request_id,
                        approved: false,
                        note: Some(note.into()),
                    }));
                    Some((
                        BackgroundTaskStatus::Cancelled,
                        AppError::Cancelled(note.into()),
                    ))
                }
            };
            if let Some((st, error)) = failure {
                self.background_tracker.finish_task(
                    &bg_task_id,
                    st,
                    error.to_string(),
                    sink.as_ref(),
                );
                return Err(error);
            }
            self.background_tracker.update_task(
                &bg_task_id,
                Some(BackgroundTaskStatus::Running),
                None,
                Some(Some("running".into())),
                Some(format!("Running in {}", effective_cwd.display())),
                None,
                sink.as_ref(),
            );
        }

        if let (Some(id), Some(target)) = (&conv_id_opt, &bound_root) {
            if let Err(error) = self
                .activate_workspace_target(id, mode, target, sink.as_ref())
                .await
            {
                self.background_tracker.finish_task(
                    &bg_task_id,
                    BackgroundTaskStatus::Failed,
                    error.to_string(),
                    sink.as_ref(),
                );
                return Err(error);
            }
        }

        let (chunk_sink, chunk_exec_id, chunk_conv_id) =
            (Arc::clone(&sink), exec_id.clone(), conv_id_opt.clone());
        let on_chunk: TerminalChunkCallback = Arc::new(move |stream, chunk| {
            chunk_sink.emit(RunEvent::TerminalStreamChunk(TerminalStreamChunkPayload {
                exec_id: chunk_exec_id.clone(),
                conversation_id: chunk_conv_id.clone(),
                stream: stream.to_string(),
                chunk: chunk.to_string(),
            }));
        });

        let execution = async {
            match size {
                Some(size) => {
                    host.exec_pty(&req, &sandbox_policy, size, Some(on_chunk))
                        .await
                }
                None => {
                    host.exec_terminal_with_policy(&req, &sandbox_policy, Some(on_chunk))
                        .await
                }
            }
        };
        tokio::pin!(execution);
        let outcome = tokio::select! {
            biased;
            true = async { cancel_rx.wait_for(|c| *c).await.is_ok() } => match host.cancel_terminal(&exec_id).await {
                Ok(true) => execution.await,
                Ok(false) => Err(AppError::Cancelled("Terminal command cancelled".into())),
                Err(error) => Err(error),
            },
            result = &mut execution => result,
        };
        let mut res = match outcome {
            Ok(result) => {
                let st = if result.exit_code == 0 {
                    BackgroundTaskStatus::Completed
                } else {
                    BackgroundTaskStatus::Failed
                };
                self.background_tracker.finish_task(
                    &bg_task_id,
                    st,
                    format!("exit={} ({}ms)", result.exit_code, result.duration_ms),
                    sink.as_ref(),
                );
                result
            }
            Err(err) => {
                let st = if matches!(err, AppError::Cancelled(_)) {
                    BackgroundTaskStatus::Cancelled
                } else {
                    BackgroundTaskStatus::Failed
                };
                self.background_tracker.finish_task(
                    &bg_task_id,
                    st,
                    err.to_string(),
                    sink.as_ref(),
                );
                return Err(err);
            }
        };

        let combined_chars = res.stdout.chars().count() + res.stderr.chars().count();
        if res.stored_output_id.is_none() && combined_chars > DEFAULT_STORED_OUTPUT_INLINE_CHARS {
            let full = format!("STDOUT:\n{}\n\nSTDERR:\n{}", res.stdout, res.stderr);
            let preview: String = full
                .chars()
                .take(DEFAULT_STORED_OUTPUT_INLINE_CHARS)
                .collect();
            if let Ok(saved) = self.store.save_stored_output_for_conversation(
                conv_id_opt.as_deref(),
                &StoredOutput {
                    ref_id: format!("ref_term_{}", Uuid::new_v4().simple()),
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
        if let Err(err) = self.record_user_trace(
            exec_id,
            conv_id_opt.unwrap_or_else(|| "terminal".to_string()),
            "executing_tool",
            "terminal_exec",
            (res.exit_code != 0).then(|| "TRM-006".to_string()),
            format!("exit={} ms={} cmd={}", res.exit_code, res.duration_ms, cmd),
        ) {
            tracing::warn!(code = "TRC-003", error = %err, "Failed to append terminal run_trace");
        }
        Ok(res)
    }

    pub async fn cancel_terminal_command(&self, exec_id: &str) -> AppResult<bool> {
        for key in [
            RoutedTaskId::Terminal(exec_id).task_id(),
            crate::dispatch_ssh::remote_terminal_task_id(exec_id),
        ] {
            if self
                .background_tracker
                .prepare_cancel(&key)
                .is_some_and(|route| route.callback_triggered)
            {
                return Ok(true);
            }
        }
        match &self.workspace_host {
            Some(host) => host.cancel_terminal(exec_id).await,
            None => Ok(false),
        }
    }
}

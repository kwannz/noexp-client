//! 职责：代码审阅、Git 检查点安全回滚/单文件恢复、结构化 Diff 及受控提交/推送分发（`dispatch_review.rs`）。
//! 边界与依赖：归属 `crates/app`，协调 `WorkspaceHost`、`AskGate`、`core::guard::hooks` 与 `store::SqliteStore`。
//! 核心不变量/约束：运行中会话拒绝回滚或提交（`WKS-060`）；回滚前强制创建安全检查点（`GIT-014`）；`git push` 每次必经 `AskGate` 确认。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use core::guard::hooks::{run_pre_commit_hooks, HookExecutionContext};
use core::guard::mode_policy::ModeCapability;
use core::guard::AskOutcome;
use kernel::{
    AppError, AppResult, ErrorClass, EventSink, GitCheckpoint, MessageNode, MessageRole,
    RiskCategory, RuleLayer, RunErrorPayload, RunEvent, StructuredDiff, WorkspaceHost,
};
use tokio::sync::watch;
use uuid::Uuid;

use crate::dispatch::guard_ask_request;
use crate::wiring::AppContext;

impl AppContext {
    pub(crate) fn refuse_while_run_active(&self, conversation_id: &str) -> AppResult<()> {
        if self.pi.is_conversation_active(conversation_id) {
            return Err(crate::pi::PiRuntime::history_busy_error());
        }
        Ok(())
    }

    pub(crate) async fn cleanup_conversation_checkpoints(&self, conversation_id: &str) {
        let Some(host) = &self.workspace_host else {
            return;
        };
        let Ok(conv) = self.store.get_conversation(conversation_id) else {
            return;
        };
        if let Ok(active_cwd) = Self::active_workspace_dir(&conv) {
            if let Err(err) = host
                .delete_conversation_checkpoints(&active_cwd, conversation_id)
                .await
            {
                tracing::warn!(module = "GIT", code = %err.code(), conversation_id, error = %err, "Failed to delete conversation Git checkpoint refs");
            }
        }
    }

    fn find_checkpoint(
        &self,
        conversation_id: &str,
        checkpoint_id: &str,
    ) -> AppResult<GitCheckpoint> {
        self.store
            .list_git_checkpoints(conversation_id)?
            .into_iter()
            .find(|c| c.id == checkpoint_id)
            .ok_or_else(|| AppError::NotFound(format!("Checkpoint not found: {checkpoint_id}")))
    }

    async fn create_pre_rollback_checkpoint(
        &self,
        host: &dyn WorkspaceHost,
        conversation_id: &str,
        active_cwd: &str,
        cp: &GitCheckpoint,
        prefix: &str,
        action_desc: &str,
    ) -> AppResult<()> {
        let short_id: String = cp.id.chars().take(8).collect();
        let turn_idx = drivers::workspace_git::parse_turn_index_from_label(&cp.label);
        let safety_cp = host
            .create_turn_checkpoint(conversation_id, active_cwd, turn_idx, &format!("{prefix}:{short_id}"))
            .await
            .map_err(|err| {
                AppError::coded(
                    "GIT-014",
                    ErrorClass::Transient,
                    format!("Aborted {action_desc} because pre-rollback safety checkpoint failed: {err}"),
                )
            })?;
        if let Err(err) = self.store.save_git_checkpoint(&safety_cp) {
            tracing::warn!(module = "GIT", code = %err.code(), conversation_id, checkpoint_id = %safety_cp.id, error = %err, "Failed to persist pre-rollback safety checkpoint metadata");
        }
        Ok(())
    }

    pub async fn rollback_checkpoint_with_options(
        &self,
        conversation_id: &str,
        checkpoint_id: &str,
        truncate_conversation: bool,
    ) -> AppResult<String> {
        let _history_edit = self.pi.begin_history_edit(conversation_id)?;
        let (_conv, active_cwd, _write_lock) = self
            .lock_bound_folder_for_mutation(conversation_id, ModeCapability::FileWrite)
            .await?;
        self.refuse_while_run_active(conversation_id)?;
        let cp = self.find_checkpoint(conversation_id, checkpoint_id)?;
        let summary = if let Some(host) = &self.workspace_host {
            self.create_pre_rollback_checkpoint(
                host.as_ref(),
                conversation_id,
                &active_cwd,
                &cp,
                "pre-rollback",
                "rollback",
            )
            .await?;
            host.rollback_checkpoint(&active_cwd, &cp.snapshot_ref)
                .await?
        } else {
            format!(
                "Checkpoint '{}' ({}) verified (WorkspaceHost driver not attached)",
                cp.label, cp.snapshot_ref
            )
        };
        if truncate_conversation {
            let removed = self.truncate_conversation_for_checkpoint(conversation_id, &cp)?;
            return Ok(format!(
                "{summary}; truncated {removed} message(s) from conversation"
            ));
        }
        Ok(summary)
    }

    pub(crate) async fn revert_checkpoint_file(
        &self,
        conversation_id: &str,
        checkpoint_id: &str,
        file_path: &str,
    ) -> AppResult<String> {
        let _history_edit = self.pi.begin_history_edit(conversation_id)?;
        let (_conv, active_cwd, _write_lock) = self
            .lock_bound_folder_for_mutation(conversation_id, ModeCapability::FileWrite)
            .await?;
        self.refuse_while_run_active(conversation_id)?;
        let cp = self.find_checkpoint(conversation_id, checkpoint_id)?;
        let host = self.require_workspace_host()?;
        self.create_pre_rollback_checkpoint(
            host.as_ref(),
            conversation_id,
            &active_cwd,
            &cp,
            "pre-rollback:file",
            "single-file revert",
        )
        .await?;
        host.revert_file_to_checkpoint(&active_cwd, &cp.snapshot_ref, file_path)
            .await
    }

    pub(crate) async fn get_structured_diff(
        &self,
        conversation_id: &str,
        scope: Option<&str>,
        checkpoint_id: Option<&str>,
    ) -> AppResult<StructuredDiff> {
        let active_cwd =
            Self::active_workspace_dir(&self.store.get_conversation(conversation_id)?)?;
        let effective_scope = match scope.map(str::trim) {
            Some("conversation") => "conversation",
            Some("working_tree") => "working_tree",
            Some("this_turn") | Some("") | None => "this_turn",
            Some(other) => {
                return Err(AppError::InvalidInput(format!(
                    "Unsupported structured diff scope '{other}'; expected 'working_tree', 'this_turn' or 'conversation'"
                )));
            }
        };
        let mut checkpoints = self.store.list_git_checkpoints(conversation_id)?;
        checkpoints.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        let non_rb = |c: &&GitCheckpoint| !c.label.starts_with("pre-rollback:");

        let (from_ref, to_ref) = if effective_scope == "working_tree" {
            (None, None)
        } else if effective_scope == "conversation" {
            (
                checkpoints
                    .iter()
                    .find(non_rb)
                    .map(|c| c.snapshot_ref.clone()),
                None,
            )
        } else if let Some(req_id) = checkpoint_id.map(str::trim).filter(|s| !s.is_empty()) {
            let idx = checkpoints
                .iter()
                .position(|c| c.id == req_id)
                .ok_or_else(|| AppError::NotFound(format!("Checkpoint not found: {req_id}")))?;
            let next = checkpoints
                .iter()
                .skip(idx + 1)
                .find(non_rb)
                .map(|c| c.snapshot_ref.clone());
            (Some(checkpoints[idx].snapshot_ref.clone()), next)
        } else {
            (
                checkpoints
                    .iter()
                    .rev()
                    .find(non_rb)
                    .map(|c| c.snapshot_ref.clone()),
                None,
            )
        };

        self.require_workspace_host()?
            .structured_diff(
                &active_cwd,
                from_ref.as_deref(),
                to_ref.as_deref(),
                effective_scope,
            )
            .await
    }

    pub(crate) async fn review_hunk(
        &self,
        conversation_id: &str,
        scope: &str,
        checkpoint_id: Option<&str>,
        file_path: &str,
        hunk: &kernel::DiffHunk,
        decision: kernel::HunkDecision,
    ) -> AppResult<String> {
        let _history_edit = self.pi.begin_history_edit(conversation_id)?;
        let (_conv, cwd, _lock) = self
            .lock_bound_folder_for_mutation(conversation_id, ModeCapability::FileWrite)
            .await?;
        self.refuse_while_run_active(conversation_id)?;
        let diff = self
            .get_structured_diff(conversation_id, Some(scope), checkpoint_id)
            .await?;
        if !diff
            .files
            .iter()
            .any(|file| file.path == file_path && file.hunks.contains(hunk))
        {
            return Err(AppError::InvalidInput(
                "The selected hunk changed. Refresh the review.".into(),
            ));
        }
        let base = diff
            .base_ref
            .ok_or_else(|| AppError::InvalidInput("This diff has no Git base".into()))?;
        let host = self.require_workspace_host()?;
        let safety = host
            .create_turn_checkpoint(conversation_id, &cwd, 0, "pre-rollback:hunk")
            .await?;
        self.store.save_git_checkpoint(&safety)?;
        let result = drivers::workspace_git::hunks::review_hunk(
            &cwd,
            file_path,
            &base,
            diff.head_ref
                .as_deref()
                .filter(|target| *target != "working-tree"),
            hunk,
            decision,
        )
        .await?;
        self.workspace_dirty_cache.invalidate(&cwd);
        Ok(result)
    }

    pub(crate) async fn commit_workspace_changes(
        &self,
        conversation_id: &str,
        subject: &str,
        body: &str,
        files: &[String],
        sink: Arc<dyn EventSink>,
    ) -> AppResult<String> {
        let _history_edit = self.pi.begin_history_edit(conversation_id)?;
        let (conv, active_cwd, _write_lock) = self
            .lock_bound_folder_for_mutation(conversation_id, ModeCapability::GitCommit)
            .await?;
        self.refuse_while_run_active(conversation_id)?;
        let clean_subject = subject.trim();
        if clean_subject.is_empty() {
            return Err(AppError::InvalidInput(
                "Commit subject cannot be empty".to_string(),
            ));
        }
        if files.is_empty() {
            return Err(AppError::InvalidInput(
                "Select at least one file to commit".to_string(),
            ));
        }

        let config = self.store.get_config()?;
        let host = self.require_workspace_host()?;
        let commit_run_id = format!("commit-{}", Uuid::new_v4().simple());
        let (_cancel_tx, cancel_rx) = watch::channel(false);
        run_pre_commit_hooks(
            &HookExecutionContext {
                workspace_root: Path::new(&active_cwd),
                data_dir: Some(self.data_dir.as_path()),
                conversation_id,
                run_id: &commit_run_id,
                permission_mode: conv.permission_mode,
                config: &config,
                store: self.store.as_ref(),
                ask_gate: self.approval_gate.as_ref(),
                workspace_host: Some(host.as_ref()),
                sink: Arc::clone(&sink),
                cancel_rx,
            },
            files,
        )
        .await?;

        let clean_body = body.trim();
        let full_message = if clean_body.is_empty() {
            clean_subject.to_string()
        } else {
            format!("{clean_subject}\n\n{clean_body}")
        };
        host.git_commit(&active_cwd, &full_message, files)
            .await
            .inspect_err(|err| {
                if err.code() == "GIT-022" {
                    sink.emit(RunEvent::Error(RunErrorPayload {
                        run_id: commit_run_id,
                        conversation_id: conversation_id.to_string(),
                        message_id: String::new(),
                        message: err.to_string(),
                        retry_attempt: None,
                        terminal: false,
                        error_code: Some(err.code().to_string()),
                        source_file: None,
                        source_line: None,
                        module_path: Some("app::dispatch_review".to_string()),
                        seq: None,
                        error_class: Some(err.class()),
                    }));
                }
            })
    }

    pub(crate) async fn push_workspace_branch(
        &self,
        conversation_id: &str,
        remote: Option<&str>,
        branch: Option<&str>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<String> {
        let active_cwd =
            Self::active_workspace_dir(&self.store.get_conversation(conversation_id)?)?;
        let host = self.require_workspace_host()?;
        let (target_remote, target_branch) =
            drivers::workspace_git::resolve_push_target(&active_cwd, remote, branch).await?;
        let cmd_str = format!("git push -- {target_remote} {target_branch}");
        let ask_req = guard_ask_request(
            conversation_id,
            RiskCategory::HighRiskSsh,
            format!("Push branch '{target_branch}' to remote '{target_remote}'"),
            format!("Pushing commits to '{target_remote}/{target_branch}' modifies a remote repository and requires explicit confirmation every time."),
            "fixed.git_push_confirm".to_string(),
            RuleLayer::Fixed,
            Some(cmd_str.clone()),
            vec![
                format!("Remote: {target_remote}"),
                format!("Branch: {target_branch}"),
                format!("Command: {cmd_str}"),
            ],
        );
        let (_cancel_tx, mut cancel_rx) = watch::channel(false);
        match self
            .approval_gate
            .ask_and_wait(None, ask_req, Some(&mut cancel_rx), sink.as_ref())
            .await
        {
            AskOutcome::Approved { .. } => {
                host.git_push(&active_cwd, Some(&target_remote), Some(&target_branch))
                    .await
            }
            AskOutcome::Denied { error, .. } => Err(error),
            AskOutcome::Cancelled => Err(AppError::Cancelled(
                "Git push cancelled while awaiting confirmation".to_string(),
            )),
        }
    }

    fn truncate_conversation_for_checkpoint(
        &self,
        conversation_id: &str,
        cp: &GitCheckpoint,
    ) -> AppResult<usize> {
        let active_path = self.store.get_active_path(conversation_id)?;
        let turn_idx = drivers::workspace_git::parse_turn_index_from_label(&cp.label);
        let root_cut_id = if turn_idx >= 1 {
            active_path
                .iter()
                .filter(|n| n.role == MessageRole::User)
                .nth((turn_idx - 1) as usize)
                .map(|n| n.id.clone())
        } else {
            active_path
                .iter()
                .find(|n| n.created_at > cp.created_at)
                .map(|n| n.id.clone())
        };
        let Some(root_cut_id) = root_cut_id else {
            return Ok(0);
        };

        let by_id: HashMap<String, MessageNode> = self
            .store
            .get_conversation_nodes(conversation_id)?
            .into_iter()
            .map(|n| (n.id.clone(), n))
            .collect();
        let (mut post_order, mut visited, mut stack) =
            (Vec::new(), HashSet::new(), vec![(root_cut_id, false)]);
        while let Some((node_id, expanded)) = stack.pop() {
            if expanded {
                post_order.push(node_id);
            } else if visited.insert(node_id.clone()) {
                stack.push((node_id.clone(), true));
                if let Some(node) = by_id.get(&node_id) {
                    stack.extend(node.children_ids.iter().cloned().map(|c| (c, false)));
                }
            }
        }

        let mut deleted = 0usize;
        for id in post_order {
            if self.store.delete_message_node(&id)? {
                deleted = deleted.saturating_add(1);
            }
        }
        Ok(deleted)
    }
}

//! 职责：代码审阅、Git 检查点安全回滚/单文件恢复、结构化 Diff 及受控提交/推送分发（`dispatch_review.rs`）。
//! 边界与依赖：归属 `crates/app`，协调 `WorkspaceHost`、`AskGate`、`core::guard::hooks` 与 `store::SqliteStore`。
//! 核心不变量/约束：运行中会话拒绝回滚或提交（`WKS-060`）；回滚前强制创建安全检查点（`GIT-014`）；`git push` 每次必经 `AskGate` 确认。

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use core::guard::hooks::{run_pre_commit_hooks, HookExecutionContext};
use core::guard::mode_policy::{require_mode_capability, ModeCapability};
use core::guard::AskOutcome;
use core::prompt::text_gen::{
    generate_branch_name_via_gateway, generate_commit_message_via_gateway, CommitMessageDraft,
};
use kernel::{
    AppError, AppResult, AskKind, AskRequest, ErrorClass, EventSink, GitCheckpoint, MessageNode,
    MessageRole, RiskCategory, RuleLayer, RunErrorPayload, RunEvent, StructuredDiff, WorkspaceHost,
};
use tokio::sync::watch;
use uuid::Uuid;

use crate::wiring::AppContext;

impl AppContext {
    fn refuse_while_run_active(&self, conversation_id: &str) -> AppResult<()> {
        if self.pi.is_conversation_active(conversation_id) {
            return Err(AppError::coded(
                "WKS-060",
                ErrorClass::UserFixable,
                "This conversation is still running. Wait for it to finish or stop it, then roll back, revert or commit.",
            ));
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
        let Some(active_cwd) = conv
            .worktree_path
            .as_deref()
            .or(conv.workspace_root.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        if let Err(err) = host
            .delete_conversation_checkpoints(active_cwd, conversation_id)
            .await
        {
            tracing::warn!(module = "GIT", code = %err.code(), conversation_id, error = %err, "Failed to delete conversation Git checkpoint refs");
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
            .create_turn_checkpoint(
                conversation_id,
                active_cwd,
                turn_idx,
                &format!("{prefix}:{short_id}"),
            )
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
        let (_conv, active_cwd, _write_lock) =
            self.lock_bound_folder_for_write(conversation_id).await?;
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

    pub async fn revert_checkpoint_file(
        &self,
        conversation_id: &str,
        checkpoint_id: &str,
        file_path: &str,
    ) -> AppResult<String> {
        let (_conv, active_cwd, _write_lock) =
            self.lock_bound_folder_for_write(conversation_id).await?;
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

    pub async fn get_structured_diff(
        &self,
        conversation_id: &str,
        scope: Option<&str>,
        checkpoint_id: Option<&str>,
    ) -> AppResult<StructuredDiff> {
        let conv = self.store.get_conversation(conversation_id)?;
        let active_cwd = Self::active_workspace_dir(&conv)?;
        let effective_scope = match scope.map(str::trim) {
            Some("conversation") => "conversation",
            Some("this_turn") | Some("") | None => "this_turn",
            Some(other) => {
                return Err(AppError::InvalidInput(format!(
                    "Unsupported structured diff scope '{other}'; expected 'this_turn' or 'conversation'"
                )));
            }
        };

        let mut checkpoints = self.store.list_git_checkpoints(conversation_id)?;
        checkpoints.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        let non_rollback = |c: &&GitCheckpoint| !c.label.starts_with("pre-rollback:");

        let (from_ref, to_ref) = if effective_scope == "conversation" {
            let first = checkpoints
                .iter()
                .find(non_rollback)
                .or_else(|| checkpoints.first())
                .map(|c| c.snapshot_ref.clone());
            (first, None)
        } else if let Some(req_cp_id) = checkpoint_id.map(str::trim).filter(|s| !s.is_empty()) {
            let idx = checkpoints
                .iter()
                .position(|c| c.id == req_cp_id)
                .ok_or_else(|| AppError::NotFound(format!("Checkpoint not found: {req_cp_id}")))?;
            let next = checkpoints
                .iter()
                .skip(idx + 1)
                .find(non_rollback)
                .map(|c| c.snapshot_ref.clone());
            (Some(checkpoints[idx].snapshot_ref.clone()), next)
        } else {
            let latest = checkpoints
                .iter()
                .rev()
                .find(non_rollback)
                .or_else(|| checkpoints.last())
                .map(|c| c.snapshot_ref.clone());
            (latest, None)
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

    pub async fn generate_commit_message(
        &self,
        conversation_id: &str,
        files: &[String],
    ) -> AppResult<CommitMessageDraft> {
        let conv = self.store.get_conversation(conversation_id)?;
        let active_cwd = Self::active_workspace_dir(&conv)?;
        let config = self.store.get_config()?;
        let (stat, patch) =
            drivers::workspace_git::git_diff_stat_and_patch_for_files(&active_cwd, files).await?;
        generate_commit_message_via_gateway(
            self.model_client.as_ref(),
            &config,
            &stat,
            &patch,
            None,
        )
        .await
    }

    pub async fn generate_branch_name(
        &self,
        _conversation_id: Option<&str>,
        user_message: &str,
        naming_mode: Option<&str>,
    ) -> AppResult<String> {
        let config = self.store.get_config()?;
        let candidate = generate_branch_name_via_gateway(
            self.model_client.as_ref(),
            &config,
            user_message,
            naming_mode,
        )
        .await?;
        drivers::workspace_git::validate_git_branch_name(&candidate)
    }

    pub async fn commit_workspace_changes(
        &self,
        conversation_id: &str,
        subject: &str,
        body: &str,
        files: &[String],
        sink: Arc<dyn EventSink>,
    ) -> AppResult<String> {
        let conv = self.store.get_conversation(conversation_id)?;
        require_mode_capability(conv.permission_mode, ModeCapability::GitCommit)?;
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

        let active_cwd = Self::active_workspace_dir(&conv)?;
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
        match host.git_commit(&active_cwd, &full_message, files).await {
            Ok(commit_sha) => Ok(commit_sha),
            Err(err) => {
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
                Err(err)
            }
        }
    }

    pub async fn push_workspace_branch(
        &self,
        conversation_id: &str,
        remote: Option<&str>,
        branch: Option<&str>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<String> {
        let conv = self.store.get_conversation(conversation_id)?;
        let active_cwd = Self::active_workspace_dir(&conv)?;
        let host = self.require_workspace_host()?;
        let (target_remote, target_branch) =
            drivers::workspace_git::resolve_push_target(&active_cwd, remote, branch).await?;

        let ask_req = AskRequest {
            request_id: Uuid::new_v4().to_string(),
            conversation_id: conversation_id.to_string(),
            space_id: None,
            kind: AskKind::GuardAction,
            category: RiskCategory::HighRiskSsh,
            summary: format!("Push branch '{target_branch}' to remote '{target_remote}'"),
            why_asked: format!(
                "Pushing commits to '{target_remote}/{target_branch}' modifies a remote repository and requires explicit confirmation every time."
            ),
            rule_id: Some("fixed.git_push_confirm".to_string()),
            rule_layer: Some(RuleLayer::Fixed),
            matched_snippet: Some(format!("git push -- {target_remote} {target_branch}")),
            merged_items: Vec::new(),
            target_url: None,
            actions_preview: vec![
                format!("Remote: {target_remote}"),
                format!("Branch: {target_branch}"),
                format!("Command: git push -- {target_remote} {target_branch}"),
            ],
            created_at: Utc::now().to_rfc3339(),
        };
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
        if active_path.is_empty() {
            return Ok(0);
        }
        let turn_idx = drivers::workspace_git::parse_turn_index_from_label(&cp.label);
        let start_node_id = if turn_idx >= 1 {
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
        let Some(root_cut_id) = start_node_id else {
            return Ok(0);
        };

        let by_id: HashMap<String, MessageNode> = self
            .store
            .get_conversation_nodes(conversation_id)?
            .into_iter()
            .map(|n| (n.id.clone(), n))
            .collect();
        let mut post_order = Vec::new();
        let mut visited = HashSet::new();
        let mut stack = vec![(root_cut_id, false)];
        while let Some((node_id, expanded)) = stack.pop() {
            if expanded {
                post_order.push(node_id);
                continue;
            }
            if visited.insert(node_id.clone()) {
                stack.push((node_id.clone(), true));
                if let Some(node) = by_id.get(&node_id) {
                    for child_id in &node.children_ids {
                        stack.push((child_id.clone(), false));
                    }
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

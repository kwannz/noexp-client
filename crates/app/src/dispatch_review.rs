//! Card 5.5 Review & Checkpoint Dispatch (`crates/app/src/dispatch_review.rs`):
//! - R3 safe rollback (pre-rollback safety checkpoint gate + optional conversation truncation),
//!   single-file revert, U13 legacy ref migration, and conversation-delete checkpoint cleanup.
//! - Extended in Card 5.5.2 (R4 structured diff) and Card 5.5.3 (R10 commit/push + R16 pre_commit).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use tokio::sync::watch;
use uuid::Uuid;

use core::guard::mode_policy::{require_mode_capability, ModeCapability};
use core::guard::AskOutcome;
use core::prompt::text_gen::{
    generate_branch_name_via_gateway, generate_commit_message_via_gateway, CommitMessageDraft,
};
use core::run::hooks::{run_pre_commit_hooks, HookExecutionContext};
use kernel::{
    AppError, AppResult, AskKind, AskRequest, ErrorClass,
    EventSink, MessageNode, MessageRole, RiskCategory, RuleLayer, RunErrorPayload,
    RunEvent, Store, StructuredDiff,
};

use crate::wiring::AppContext;

impl AppContext {
    /// U13 one-time migration hook: migrates any legacy `refs/noexp-checkpoints/<id>` refs
    /// belonging to `conversation_id` to `refs/noexp/checkpoints/<conv>/<turn>/<id>`.
    /// On failure, leaves legacy refs intact, logs `GIT-015`, and notifies the user via `EventSink`.
    pub(crate) async fn maybe_migrate_legacy_checkpoints_for_conv(
        &self,
        conversation_id: &str,
        active_cwd: &str,
        sink: Option<&dyn EventSink>,
    ) {
        let Some(host) = &self.workspace_host else {
            return;
        };
        let checkpoints = match self.store.list_git_checkpoints(conversation_id) {
            Ok(list) => list,
            Err(err) => {
                tracing::warn!(
                    module = "GIT",
                    code = %err.code(),
                    conversation_id,
                    error = %err,
                    "Failed to load stored checkpoints for U13 migration check"
                );
                return;
            }
        };
        if checkpoints.is_empty() {
            return;
        }
        match host.migrate_legacy_checkpoints(active_cwd, &checkpoints).await {
            Ok(migrated) if migrated > 0 => {
                tracing::info!(
                    module = "GIT",
                    code = "GIT-015",
                    conversation_id,
                    migrated,
                    "Migrated legacy refs/noexp-checkpoints/* refs to refs/noexp/checkpoints/*"
                );
            }
            Ok(_) => {}
            Err(err) => {
                let message = format!(
                    "Checkpoint ref migration failed (legacy refs preserved): {err}"
                );
                tracing::error!(
                    module = "GIT",
                    code = %err.code(),
                    conversation_id,
                    error = %err,
                    "{message}"
                );
                if let Some(s) = sink {
                    s.emit(RunEvent::Error(RunErrorPayload {
                        run_id: String::new(),
                        conversation_id: conversation_id.to_string(),
                        message_id: String::new(),
                        message,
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
            }
        }
    }

    /// Rollback, single-file revert and commit change the files a run of this chat may be writing
    /// (or waiting for approval to write), so they are refused until the run ends; nothing queues.
    fn refuse_while_run_active(&self, conversation_id: &str) -> AppResult<()> {
        if self.runner.is_conversation_active(conversation_id) {
            return Err(AppError::coded(
                "WKS-060",
                ErrorClass::UserFixable,
                "This conversation is still running. Wait for it to finish or stop it, then roll back, revert or commit.",
            ));
        }
        Ok(())
    }

    /// Cleans up all `refs/noexp/checkpoints/<conv_id>/*` refs before deleting a conversation.
    pub(crate) async fn cleanup_conversation_checkpoints(&self, conversation_id: &str) {
        let Some(host) = &self.workspace_host else {
            return;
        };
        let conv = match self.store.get_conversation(conversation_id) {
            Ok(c) => c,
            Err(_not_found) => return,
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
            tracing::warn!(
                module = "GIT",
                code = %err.code(),
                conversation_id,
                error = %err,
                "Failed to delete conversation Git checkpoint refs"
            );
        }
    }

    /// R3 safe rollback:
    /// 1. Runs U13 migration check.
    /// 2. Creates a pre-rollback safety checkpoint FIRST — aborts rollback if it fails!
    /// 3. Restores working tree byte-for-byte via temp index (HEAD & `.git/index` untouched).
    /// 4. Optionally truncates conversation messages from the target turn onward.
    pub async fn rollback_checkpoint_with_options(
        &self,
        conversation_id: &str,
        checkpoint_id: &str,
        truncate_conversation: bool,
        sink: Option<&dyn EventSink>,
    ) -> AppResult<String> {
        let (_conv, active_cwd, _write_lock) = self.lock_bound_folder_for_write(conversation_id).await?;
        self.refuse_while_run_active(conversation_id)?;
        self.maybe_migrate_legacy_checkpoints_for_conv(conversation_id, &active_cwd, sink)
            .await;

        let checkpoints = self.store.list_git_checkpoints(conversation_id)?;
        let cp = checkpoints
            .into_iter()
            .find(|c| c.id == checkpoint_id)
            .ok_or_else(|| AppError::NotFound(format!("Checkpoint not found: {checkpoint_id}")))?;

        let summary = if let Some(host) = &self.workspace_host {
            let short_id: String = cp.id.chars().take(8).collect();
            let turn_idx = drivers::workspace_git::parse_turn_index_from_label(&cp.label);
            let safety_label = format!("pre-rollback:{short_id}");
            let safety_cp = host
                .create_turn_checkpoint(conversation_id, &active_cwd, turn_idx, &safety_label)
                .await
                .map_err(|err| {
                    AppError::coded(
                        "GIT-014",
                        ErrorClass::Transient,
                        format!(
                            "Aborted rollback because pre-rollback safety checkpoint failed: {err}"
                        ),
                    )
                })?;
            if let Err(err) = self.store.save_git_checkpoint(&safety_cp) {
                tracing::warn!(
                    module = "GIT",
                    code = %err.code(),
                    conversation_id,
                    checkpoint_id = %safety_cp.id,
                    error = %err,
                    "Failed to persist pre-rollback safety checkpoint metadata"
                );
            }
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

    /// R3 / R4 single-file revert to a checkpoint (creating a pre-rollback safety checkpoint first).
    pub async fn revert_checkpoint_file(
        &self,
        conversation_id: &str,
        checkpoint_id: &str,
        file_path: &str,
        sink: Option<&dyn EventSink>,
    ) -> AppResult<String> {
        let (_conv, active_cwd, _write_lock) = self.lock_bound_folder_for_write(conversation_id).await?;
        self.refuse_while_run_active(conversation_id)?;
        self.maybe_migrate_legacy_checkpoints_for_conv(conversation_id, &active_cwd, sink)
            .await;

        let checkpoints = self.store.list_git_checkpoints(conversation_id)?;
        let cp = checkpoints
            .into_iter()
            .find(|c| c.id == checkpoint_id)
            .ok_or_else(|| AppError::NotFound(format!("Checkpoint not found: {checkpoint_id}")))?;

        let host = self.workspace_host.as_ref().ok_or_else(|| {
            AppError::coded(
                "WKS-010",
                ErrorClass::UserFixable,
                "WorkspaceHost driver is not attached to this runtime",
            )
        })?;
        let short_id: String = cp.id.chars().take(8).collect();
        let turn_idx = drivers::workspace_git::parse_turn_index_from_label(&cp.label);
        let safety_label = format!("pre-rollback:file:{short_id}");
        let safety_cp = host
            .create_turn_checkpoint(conversation_id, &active_cwd, turn_idx, &safety_label)
            .await
            .map_err(|err| {
                AppError::coded(
                    "GIT-014",
                    ErrorClass::Transient,
                    format!(
                        "Aborted single-file revert because pre-rollback safety checkpoint failed: {err}"
                    ),
                )
            })?;
        if let Err(err) = self.store.save_git_checkpoint(&safety_cp) {
            tracing::warn!(
                module = "GIT",
                code = %err.code(),
                conversation_id,
                checkpoint_id = %safety_cp.id,
                error = %err,
                "Failed to persist single-file pre-rollback safety checkpoint metadata"
            );
        }
        host.revert_file_to_checkpoint(&active_cwd, &cp.snapshot_ref, file_path)
            .await
    }

    /// R4: Computes a structured diff from Git for `"this_turn"` (checkpoint N..N+1/working tree)
    /// or `"conversation"` (first checkpoint..working tree). Frontend only renders the returned DTO.
    pub async fn get_structured_diff(
        &self,
        conversation_id: &str,
        scope: Option<&str>,
        checkpoint_id: Option<&str>,
        sink: Option<&dyn EventSink>,
    ) -> AppResult<StructuredDiff> {
        let conv = self.store.get_conversation(conversation_id)?;
        let active_cwd = Self::active_workspace_dir(&conv)?;
        self.maybe_migrate_legacy_checkpoints_for_conv(conversation_id, &active_cwd, sink)
            .await;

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
        // Sort oldest -> newest chronologically.
        checkpoints.sort_by(|a, b| a.created_at.cmp(&b.created_at).then_with(|| a.id.cmp(&b.id)));

        let (from_ref, to_ref): (Option<String>, Option<String>) =
            if effective_scope == "conversation" {
                let first = checkpoints
                    .iter()
                    .find(|c| !c.label.starts_with("pre-rollback:"))
                    .or_else(|| checkpoints.first())
                    .map(|c| c.snapshot_ref.clone());
                (first, None)
            } else if let Some(req_cp_id) = checkpoint_id.map(str::trim).filter(|s| !s.is_empty()) {
                let idx = checkpoints
                    .iter()
                    .position(|c| c.id == req_cp_id)
                    .ok_or_else(|| {
                        AppError::NotFound(format!("Checkpoint not found: {req_cp_id}"))
                    })?;
                let from = Some(checkpoints[idx].snapshot_ref.clone());
                let next = checkpoints
                    .iter()
                    .skip(idx + 1)
                    .find(|c| !c.label.starts_with("pre-rollback:"))
                    .map(|c| c.snapshot_ref.clone());
                (from, next)
            } else {
                let latest = checkpoints
                    .iter()
                    .rev()
                    .find(|c| !c.label.starts_with("pre-rollback:"))
                    .or_else(|| checkpoints.last())
                    .map(|c| c.snapshot_ref.clone());
                (latest, None)
            };

        let host = self.workspace_host.as_ref().ok_or_else(|| {
            AppError::coded(
                "WKS-010",
                ErrorClass::UserFixable,
                "WorkspaceHost driver is not attached to this runtime",
            )
        })?;
        host.structured_diff(
            &active_cwd,
            from_ref.as_deref(),
            to_ref.as_deref(),
            effective_scope,
        )
        .await
    }

    /// R10: Generates a strict JSON `{ subject, body }` commit message draft from the workspace
    /// diff with the configured Terra model
    /// with thinking disabled. Never returns placeholder text on parse/network error.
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

    /// R10: Generates a validated Git branch name from a user request via
    /// the configured Terra model and validates it with `validate_git_branch_name`.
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

    /// R10 + R16 `pre_commit`:
    /// 1. Triggers R16 `pre_commit` lifecycle hooks (R1 sandbox + M3 guard + NOEXP_HOOK_ACTIVE=1).
    ///    Non-zero exit or policy block aborts commit immediately.
    /// 2. Stages & commits ONLY the checked `files` via `WorkspaceHost::git_commit`.
    /// 3. Post-commit invariant verifies HEAD committed files == checked files; on mismatch emits
    ///    a user-facing error event and returns explicit `GIT-022`.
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
        let host = self.workspace_host.as_ref().ok_or_else(|| {
            AppError::coded(
                "WKS-010",
                ErrorClass::UserFixable,
                "WorkspaceHost driver is not attached to this runtime",
            )
        })?;

        let commit_run_id = format!("commit-{}", Uuid::new_v4().simple());
        let (_cancel_tx, cancel_rx) = watch::channel(false);
        let hook_ctx = HookExecutionContext {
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
        };
        run_pre_commit_hooks(&hook_ctx, files).await?;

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

    /// R10 Push (single entry): ALWAYS routes through `AskGate` showing the resolved remote &
    /// branch with `RuleLayer::Fixed` and `run_id = None` (NEVER offers "remember my choice").
    pub async fn push_workspace_branch(
        &self,
        conversation_id: &str,
        remote: Option<&str>,
        branch: Option<&str>,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<String> {
        let conv = self.store.get_conversation(conversation_id)?;
        let active_cwd = Self::active_workspace_dir(&conv)?;
        let host = self.workspace_host.as_ref().ok_or_else(|| {
            AppError::coded(
                "WKS-010",
                ErrorClass::UserFixable,
                "WorkspaceHost driver is not attached to this runtime",
            )
        })?;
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
        cp: &kernel::GitCheckpoint,
    ) -> AppResult<usize> {
        let active_path = self.store.get_active_path(conversation_id)?;
        if active_path.is_empty() {
            return Ok(0);
        }
        let turn_idx = drivers::workspace_git::parse_turn_index_from_label(&cp.label);
        let start_node_id = if turn_idx >= 1 {
            let mut seen_user_turns: u32 = 0;
            let mut target: Option<String> = None;
            for node in &active_path {
                if node.role == MessageRole::User {
                    seen_user_turns = seen_user_turns.saturating_add(1);
                    if seen_user_turns == turn_idx {
                        target = Some(node.id.clone());
                        break;
                    }
                }
            }
            target
        } else {
            active_path
                .iter()
                .find(|node| node.created_at > cp.created_at)
                .map(|node| node.id.clone())
        };

        let Some(root_cut_id) = start_node_id else {
            return Ok(0);
        };

        // Collect the full subtree rooted at `root_cut_id` in post-order (leaves first)
        // so `store.delete_message_node` deletes every node cleanly without leaving orphans.
        let all_nodes = self.store.get_conversation_nodes(conversation_id)?;
        let by_id: HashMap<String, MessageNode> = all_nodes
            .into_iter()
            .map(|n| (n.id.clone(), n))
            .collect();

        let mut post_order: Vec<String> = Vec::new();
        let mut visited: HashSet<String> = HashSet::new();
        let mut stack: Vec<(String, bool)> = vec![(root_cut_id, false)];
        while let Some((node_id, expanded)) = stack.pop() {
            if expanded {
                post_order.push(node_id);
                continue;
            }
            if !visited.insert(node_id.clone()) {
                continue;
            }
            stack.push((node_id.clone(), true));
            if let Some(node) = by_id.get(&node_id) {
                for child_id in &node.children_ids {
                    stack.push((child_id.clone(), false));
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

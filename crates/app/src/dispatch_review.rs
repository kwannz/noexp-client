//! Card 5.5 Review & Checkpoint Dispatch (`crates/app/src/dispatch_review.rs`):
//! - R3 safe rollback (pre-rollback safety checkpoint gate + optional conversation truncation),
//!   single-file revert, U13 legacy ref migration, and conversation-delete checkpoint cleanup.
//! - Extended in Card 5.5.2 (R4 structured diff) and Card 5.5.3 (R10 commit/push + R16 pre_commit).

use std::collections::{HashMap, HashSet};

use kernel::{
    AppError, AppResult, Conversation, ErrorClass, EventSink, MessageNode, MessageRole,
    RunErrorPayload, RunEvent, StructuredDiff,
};

use crate::wiring::AppContext;

impl AppContext {
    pub(crate) fn active_review_workspace_dir(conv: &Conversation) -> AppResult<String> {
        conv.worktree_path
            .clone()
            .or_else(|| conv.workspace_root.clone())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                AppError::InvalidInput("No workspace bound to this conversation".to_string())
            })
    }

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
                    }));
                }
            }
        }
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
        let conv = self.store.get_conversation(conversation_id)?;
        let active_cwd = Self::active_review_workspace_dir(&conv)?;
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
        let conv = self.store.get_conversation(conversation_id)?;
        let active_cwd = Self::active_review_workspace_dir(&conv)?;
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
        let active_cwd = Self::active_review_workspace_dir(&conv)?;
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
                let first = checkpoints.first().map(|c| c.snapshot_ref.clone());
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

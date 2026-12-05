//! 职责：协调回合撤销、重做及重启恢复，绑定 pi 历史叶子和 Git 检查点。
//! 边界与依赖：复用 AppContext 写锁、SQLite 意图日志与 WorkspaceHost，不增加模型或进程入口。
//! 核心不变量：pending 先落盘，再幂等恢复 Git；JSONL 标记同步后才提交；任一失败保留待恢复意图。

use std::path::Path;

use kernel::{AppError, AppResult, GitCheckpoint, MessageRole, UndoIntent, UndoStage};
use store::UndoRecord;
use uuid::Uuid;

use crate::wiring::AppContext;

impl AppContext {
    pub async fn undo_turn(&self, conversation_id: &str) -> AppResult<String> {
        self.change_history(conversation_id, false).await
    }

    pub async fn redo_turn(&self, conversation_id: &str) -> AppResult<String> {
        self.change_history(conversation_id, true).await
    }

    async fn change_history(&self, conversation_id: &str, redo: bool) -> AppResult<String> {
        let _history_edit = self.pi.begin_history_edit(conversation_id)?;
        let (_conv, cwd, _lock) = self.lock_bound_folder_for_write(conversation_id).await?;
        if self
            .store
            .pending_undo_intents()?
            .iter()
            .any(|r| r.intent.conversation_id == conversation_id)
        {
            return Err(AppError::InvalidInput("An interrupted history operation must recover before editing this conversation. Restart the application to recover it.".into()));
        }
        let session = self.store.pi_session(conversation_id)?.ok_or_else(|| {
            AppError::InvalidInput("This conversation has no saved history to undo".into())
        })?;
        self.store.project_pi_session_incremental(
            conversation_id,
            &session.session_id,
            Path::new(&session.file),
        )?;
        let path = self.store.get_active_path(conversation_id)?;
        let entries = self.store.list_pi_entries(&session.session_id)?;
        let entry_for = |id: Option<&str>| -> AppResult<Option<String>> {
            id.map(|id| {
                entries
                    .iter()
                    .rev()
                    .find(|e| e.message_id.as_deref() == Some(id))
                    .map(|e| e.entry_id.clone())
                    .ok_or_else(|| {
                        AppError::InvalidInput(format!(
                            "Message {id} has not been saved to its history entry"
                        ))
                    })
            })
            .transpose()
        };
        let visible_leaf = path.last().map(|n| n.id.as_str());
        let cursor_tip = self
            .store
            .get_projection_cursor(&session.session_id)?
            .and_then(|cursor| cursor.last_entry_id);
        let source_entry = if crate::pi::nearest_entry_message_id(&entries, cursor_tip.as_deref())
            .as_deref()
            == visible_leaf
        {
            normalize_history_entry(&entries, cursor_tip)?
        } else {
            entry_for(visible_leaf)?
        };
        let (target_entry, target_ref, reverses) = if redo {
            let original = self
                .store
                .redo_candidate(conversation_id, source_entry.as_deref())?
                .ok_or_else(|| {
                    AppError::InvalidInput("There is no matching turn to redo".into())
                })?;
            (
                original.source_pi_entry_id,
                Some(original.source_git_ref),
                Some(original.intent.intent_id),
            )
        } else {
            let user_idx = path
                .iter()
                .rposition(|n| n.role == MessageRole::User)
                .ok_or_else(|| AppError::InvalidInput("There is no turn to undo".into()))?;
            let count = u32::try_from(path.iter().filter(|n| n.role == MessageRole::User).count())
                .map_err(|_| AppError::InvalidInput("Too many turns".into()))?;
            let user_entry = entries
                .iter()
                .find(|entry| entry.message_id.as_deref() == Some(&path[user_idx].id))
                .ok_or_else(|| {
                    AppError::InvalidInput("The user turn has no saved history entry".into())
                })?;
            let target_entry =
                normalize_history_entry(&entries, user_entry.parent_entry_id.clone())?;
            let mapped = self
                .store
                .turn_checkpoint_id(conversation_id, &path[user_idx].id)?;
            let checkpoint = self
                .store
                .list_git_checkpoints(conversation_id)?
                .into_iter()
                .find(|cp| {
                    mapped.as_ref().map_or_else(
                        || {
                            cp.label == format!("Turn {count}")
                                && cp.created_at >= path[user_idx].created_at
                        },
                        |id| &cp.id == id,
                    )
                });
            if checkpoint.is_none() {
                let ids: Vec<&str> = path[user_idx..]
                    .iter()
                    .map(|message| message.id.as_str())
                    .collect();
                let mutating =
                    self.store
                        .run_items(&ids)?
                        .values()
                        .flatten()
                        .any(|item| match &item.item {
                            kernel::RunItem::FunctionCall { name, .. } => {
                                let request = kernel::pi::BeforeToolCallRequest {
                                    kind: Default::default(),
                                    tool_call_id: None,
                                    tool_name: name.into(),
                                    input: serde_json::Value::Null,
                                    command: None,
                                };
                                crate::pi::should_materialize_turn_checkpoint(
                                    kernel::pi::PiBridgeOp::BeforeToolCall,
                                    &request,
                                )
                            }
                            kernel::RunItem::FunctionCallOutput { .. } => false,
                        });
                if mutating {
                    return Err(AppError::InvalidInput("This turn used workspace tools but has no recoverable checkpoint. Restore a saved checkpoint explicitly.".into()));
                }
            }
            let target_ref = checkpoint.map(|cp| checkpoint_anchor(&cp, count));
            (target_entry, target_ref, None)
        };
        let host = self.require_workspace_host()?;
        let source_cp = host
            .create_turn_checkpoint(conversation_id, &cwd, 0, "pre-rollback:history")
            .await?;
        self.store.save_git_checkpoint(&source_cp)?;
        let source_ref = checkpoint_anchor(&source_cp, 0);
        let target_ref = target_ref.unwrap_or_else(|| source_ref.clone());
        let record = UndoRecord {
            intent: UndoIntent {
                intent_id: Uuid::new_v4().to_string(),
                conversation_id: conversation_id.into(),
                target_pi_entry_id: target_entry,
                target_git_ref: target_ref,
                stage: UndoStage::Pending,
            },
            source_pi_entry_id: source_entry,
            source_git_ref: source_ref,
            session_id: session.session_id,
            session_file: session.file,
            workspace_path: cwd,
            reverses_intent_id: reverses,
        };
        self.store.begin_undo_intent(&record)?;
        self.complete_history_intent(&record).await?;
        self.workspace_dirty_cache
            .invalidate(&record.workspace_path);
        Ok(if redo {
            "Turn restored"
        } else {
            "Turn undone; use /redo to restore it"
        }
        .into())
    }

    pub(crate) async fn complete_history_intent(&self, record: &UndoRecord) -> AppResult<()> {
        // Repeat even after git_done: a crash can occur during a multi-file restore. The target
        // ref remains immutable and the workspace cannot be used before startup recovery ends.
        self.require_workspace_host()?
            .rollback_checkpoint(&record.workspace_path, &record.intent.target_git_ref)
            .await?;
        self.store.mark_undo_git_done(&record.intent.intent_id)?;
        self.store.write_undo_history_marker(record)?;
        self.store.project_pi_session_incremental(
            &record.intent.conversation_id,
            &record.session_id,
            Path::new(&record.session_file),
        )?;
        self.store.finish_undo_intent(record)
    }

    pub(crate) fn recover_history_on_open(&self) -> AppResult<()> {
        let pending = self.store.pending_undo_intents()?;
        if pending.is_empty() {
            return Ok(());
        }
        std::thread::scope(|scope| {
            let recovery = scope.spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(async {
                    for record in pending {
                        self.complete_history_intent(&record).await?;
                        tracing::info!(module = "GIT", intent_id = %record.intent.intent_id, "Recovered interrupted history operation");
                    }
                    Ok(())
                })
            });
            recovery
                .join()
                .map_err(|_| AppError::Internal("History recovery thread panicked".into()))?
        })
    }
}

fn checkpoint_anchor(cp: &GitCheckpoint, turn: u32) -> String {
    drivers::workspace_git::checkpoint::checkpoint_ref(&cp.conversation_id, turn, &cp.id)
}

fn normalize_history_entry(
    entries: &[store::PiEntryRecord],
    mut current: Option<String>,
) -> AppResult<Option<String>> {
    for _ in 0..=entries.len() {
        let Some(id) = current.as_deref() else {
            return Ok(None);
        };
        let entry = entries
            .iter()
            .find(|entry| entry.entry_id == id)
            .ok_or_else(|| AppError::Storage(format!("History entry is missing: {id}")))?;
        if entry.kind != "history_head" {
            return Ok(current);
        }
        current = entry.parent_entry_id.clone();
    }
    Err(AppError::Storage("History marker cycle detected".into()))
}

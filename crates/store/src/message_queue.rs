//! 职责：管理对话级持久化消息队列（`queued_messages`、`conversation_queue_state`，`R6`）、运行中插话确认与启动孤儿队列恢复（`R5`）。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo`、`crate::message_tree`、`crate::messages` 与 `kernel::QueuedMessage`。
//! 核心不变量/约束：孤儿 `dispatched`/`awaiting_confirmation` 消息在重启恢复时回退为 `pending` 并暂停队列，严禁静默丢弃或盲目重发。

use std::collections::HashSet;

use kernel::{
    AppError, AppResult, Attachment, MessageNode, MessageQueueSnapshot, MessageRole, QueuedMessage,
    QueuedMessageStatus,
};
use rusqlite::{params, Connection, Row};
use uuid::Uuid;

use crate::messages::{insert_message_node, load_branches, write_branches};
use crate::repo::{
    exec_bool, exists_by_id, now_iso, opt_trimmed, query_one, query_opt, query_vec,
    require_non_empty, RowExt,
};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const COLS: &str = "id, conversation_id, content, attachments_json, status, dispatched_run_id, created_at, updated_at";

fn status_str(status: QueuedMessageStatus) -> &'static str {
    match status {
        QueuedMessageStatus::Pending => "pending",
        QueuedMessageStatus::AwaitingConfirmation => "awaiting_confirmation",
        QueuedMessageStatus::Dispatched => "dispatched",
        QueuedMessageStatus::Completed => "completed",
        QueuedMessageStatus::Cancelled => "cancelled",
    }
}

fn parse_status(raw: &str) -> AppResult<QueuedMessageStatus> {
    match raw {
        "pending" => Ok(QueuedMessageStatus::Pending),
        "awaiting_confirmation" => Ok(QueuedMessageStatus::AwaitingConfirmation),
        "dispatched" => Ok(QueuedMessageStatus::Dispatched),
        "completed" => Ok(QueuedMessageStatus::Completed),
        "cancelled" => Ok(QueuedMessageStatus::Cancelled),
        other => Err(AppError::Storage(format!(
            "Invalid queued_messages.status value in database: '{other}'"
        ))),
    }
}

fn map_queued(row: &Row<'_>) -> AppResult<QueuedMessage> {
    Ok(QueuedMessage {
        id: row.col(0)?,
        conversation_id: row.col(1)?,
        content: row.col(2)?,
        attachments: serde_json::from_str(&row.col::<String>(3)?)?,
        status: parse_status(&row.col::<String>(4)?)?,
        dispatched_run_id: row.col(5)?,
        created_at: row.col(6)?,
        updated_at: row.col(7)?,
    })
}

fn upsert_queue_pause(
    conn: &Connection,
    conv_id: &str,
    paused: bool,
    reason: Option<&str>,
    now: &str,
) -> AppResult<()> {
    conn.execute(
        "INSERT INTO conversation_queue_state (conversation_id, paused, pause_reason, updated_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(conversation_id) DO UPDATE SET
            paused = excluded.paused, pause_reason = excluded.pause_reason, updated_at = excluded.updated_at",
        params![conv_id, i64::from(paused), reason, now],
    )
    .db()
    .map(|_| ())
}

fn read_snapshot(conn: &Connection, conv_id: &str) -> AppResult<MessageQueueSnapshot> {
    let (paused, pause_reason) = query_opt(
        conn,
        "SELECT paused, pause_reason FROM conversation_queue_state WHERE conversation_id = ?1",
        params![conv_id],
        |r| Ok((r.bool_col(0)?, r.col::<Option<String>>(1)?)),
    )?
    .unwrap_or((false, None));
    let sql = format!(
        "SELECT {COLS} FROM queued_messages
         WHERE conversation_id = ?1 AND status IN ('pending', 'awaiting_confirmation', 'dispatched')
         ORDER BY created_at ASC, rowid ASC"
    );
    Ok(MessageQueueSnapshot {
        conversation_id: conv_id.to_string(),
        paused,
        pause_reason,
        items: query_vec(conn, &sql, params![conv_id], map_queued)?,
    })
}

impl SqliteStore {
    pub fn list_message_queue(&self, conversation_id: &str) -> AppResult<MessageQueueSnapshot> {
        let conv = require_non_empty(conversation_id, "conversation_id cannot be empty")?;
        self.in_tx(|tx| read_snapshot(tx, conv))
    }

    pub fn enqueue_message(
        &self,
        conversation_id: &str,
        content: &str,
        attachments: &[Attachment],
    ) -> AppResult<QueuedMessage> {
        let conv = require_non_empty(conversation_id, "conversation_id cannot be empty")?;
        let text = content.trim();
        if text.is_empty() && attachments.is_empty() {
            return Err(AppError::InvalidInput(
                "Queued message content or attachments must be provided".into(),
            ));
        }
        kernel::validate_message_attachments(attachments)?;
        let (id, now, att_json) = (
            Uuid::new_v4().to_string(),
            now_iso(),
            serde_json::to_string(attachments)?,
        );
        self.in_tx(|tx| {
            if !exists_by_id(tx, "conversations", "id", conv)? {
                return Err(AppError::NotFound(format!("Conversation not found: {conv}")));
            }
            tx.execute(
                "INSERT INTO queued_messages (id, conversation_id, content, attachments_json, status, dispatched_run_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 'pending', NULL, ?5, ?5)",
                params![id, conv, text, att_json, now],
            )
            .db()?;
            Ok(QueuedMessage {
                id,
                conversation_id: conv.to_string(),
                content: text.to_string(),
                attachments: attachments.to_vec(),
                status: QueuedMessageStatus::Pending,
                dispatched_run_id: None,
                created_at: now.clone(),
                updated_at: now,
            })
        })
    }

    pub fn update_queued_message(
        &self,
        message_id: &str,
        content: &str,
    ) -> AppResult<QueuedMessage> {
        let id = require_non_empty(message_id, "Queued message id cannot be empty")?;
        let text = require_non_empty(content, "Queued message content cannot be empty")?;
        self.in_tx(|tx| {
            let sql = format!("SELECT {COLS} FROM queued_messages WHERE id = ?1");
            let mut item = query_one(
                tx,
                &sql,
                params![id],
                || format!("Queued message not found: {id}"),
                map_queued,
            )?;
            if item.status != QueuedMessageStatus::Pending {
                return Err(AppError::InvalidInput(format!(
                    "Cannot edit queued message in status '{}'",
                    status_str(item.status)
                )));
            }
            let now = now_iso();
            tx.execute(
                "UPDATE queued_messages SET content = ?1, updated_at = ?2 WHERE id = ?3",
                params![text, now, id],
            )
            .db()?;
            item.content = text.to_string();
            item.updated_at = now;
            Ok(item)
        })
    }

    pub fn delete_queued_message(&self, message_id: &str) -> AppResult<Option<String>> {
        let id = require_non_empty(message_id, "Queued message id cannot be empty")?;
        self.in_tx(|tx| {
            let Some((conv_id, status_raw)) = query_opt(
                tx,
                "SELECT conversation_id, status FROM queued_messages WHERE id = ?1",
                params![id],
                |r| Ok((r.col::<String>(0)?, r.col::<String>(1)?)),
            )?
            else {
                return Ok(None);
            };
            let status = parse_status(&status_raw)?;
            if status != QueuedMessageStatus::Pending {
                return Err(AppError::InvalidInput(format!(
                    "Cannot delete queued message in status '{}'",
                    status_str(status)
                )));
            }
            tx.execute("DELETE FROM queued_messages WHERE id = ?1", params![id]).db()?;
            let pending: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM queued_messages WHERE conversation_id = ?1 AND status = 'pending'",
                    params![conv_id],
                    |r| r.get(0),
                )
                .db()?;
            if pending == 0 {
                upsert_queue_pause(tx, &conv_id, false, None, &now_iso())?;
            }
            Ok(Some(conv_id))
        })
    }

    pub fn claim_queued_message(
        &self,
        conversation_id: &str,
        dispatched_run_id: &str,
        message_id: Option<&str>,
    ) -> AppResult<Option<QueuedMessage>> {
        let (conv, run) = (conversation_id.trim(), dispatched_run_id.trim());
        if conv.is_empty() || run.is_empty() {
            return Err(AppError::InvalidInput(
                "dequeue requires non-empty conversation_id and dispatched_run_id".into(),
            ));
        }
        self.in_tx(|tx| {
            let sql = format!(
                "SELECT {COLS} FROM queued_messages
                 WHERE conversation_id = ?1 AND status = 'pending'
                   AND ((?2 IS NOT NULL AND id = ?2) OR
                        (?2 IS NULL AND NOT EXISTS (
                           SELECT 1 FROM conversation_queue_state WHERE conversation_id = ?1 AND paused != 0
                        )))
                 ORDER BY created_at ASC, rowid ASC LIMIT 1"
            );
            let Some(mut item) = query_opt(tx, &sql, params![conv, message_id], map_queued)? else {
                return Ok(None);
            };
            let status = if message_id.is_some() {
                QueuedMessageStatus::AwaitingConfirmation
            } else {
                QueuedMessageStatus::Dispatched
            };
            let now = now_iso();
            if !exec_bool(
                tx,
                "UPDATE queued_messages SET status = ?4, dispatched_run_id = ?1, updated_at = ?2 WHERE id = ?3 AND status = 'pending'",
                params![run, now, item.id, status_str(status)],
            )? {
                return Ok(None);
            }
            item.status = status;
            item.dispatched_run_id = Some(run.to_string());
            item.updated_at = now;
            Ok(Some(item))
        })
    }

    pub fn confirm_run_inputs(
        &self,
        run_id: &str,
        assistant_id: &str,
        queued_ids: &[String],
    ) -> AppResult<bool> {
        self.in_immediate_tx(|tx| {
            let (conv_id, old_parent): (String, String) = tx
                .query_row(
                    "SELECT conversation_id, parent_id FROM message_nodes WHERE id = ?1 AND role = 'assistant'",
                    [assistant_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .db()?;
            let mut parent_branches = load_branches(tx, &old_parent)?
                .ok_or_else(|| AppError::Storage(format!("Parent message not found: {old_parent}")))?;
            if !parent_branches.contains(assistant_id) {
                return Err(AppError::Storage("Running assistant is missing from its parent's branches".into()));
            }
            let (mut parent, mut first, now) = (old_parent.clone(), None, now_iso());
            let fetch_sql = format!(
                "SELECT {COLS} FROM queued_messages WHERE id = ?1 AND conversation_id = ?2 AND dispatched_run_id = ?3"
            );
            for id in queued_ids {
                let item = query_opt(tx, &fetch_sql, params![id, conv_id, run_id], map_queued)?
                    .ok_or_else(|| AppError::Storage(format!("Queued input not found for run: {id}")))?;
                match item.status {
                    QueuedMessageStatus::Completed => continue,
                    QueuedMessageStatus::AwaitingConfirmation => {}
                    _ => return Err(AppError::Storage("Run input is missing its delivery reservation".into())),
                }
                let node = MessageNode {
                    id: item.id,
                    conversation_id: conv_id.clone(),
                    parent_id: Some(parent),
                    children_ids: Vec::new(),
                    active_child_id: None,
                    role: MessageRole::User,
                    model: None,
                    bot_id: None,
                    content: item.content,
                    reasoning: None,
                    reasoning_duration_ms: None,
                    muted_from_context: false,
                    token_count: 0,
                    attachments: item.attachments,
                    token_usage: None,
                    created_at: now.clone(),
                };
                insert_message_node(tx, &node)?;
                tx.execute("UPDATE queued_messages SET status = 'completed', updated_at = ?1 WHERE id = ?2", params![now, node.id]).db()?;
                if first.is_none() {
                    first = Some(node.id.clone());
                }
                parent = node.id;
            }
            let Some(first) = first else {
                return Ok(false);
            };
            parent_branches.replace(assistant_id, &first);
            write_branches(tx, &old_parent, &parent_branches)?;
            let mut last_input = load_branches(tx, &parent)?
                .ok_or_else(|| AppError::Storage(format!("Confirmed input not found: {parent}")))?;
            last_input.attach(assistant_id);
            write_branches(tx, &parent, &last_input)?;
            tx.execute("UPDATE message_nodes SET parent_id = ?1 WHERE id = ?2", params![parent, assistant_id]).db()?;
            Ok(true)
        })
    }

    pub fn set_message_queue_paused(
        &self,
        conversation_id: &str,
        paused: bool,
        reason: Option<&str>,
    ) -> AppResult<MessageQueueSnapshot> {
        let conv = require_non_empty(conversation_id, "conversation_id cannot be empty")?;
        self.in_tx(|tx| {
            upsert_queue_pause(
                tx,
                conv,
                paused,
                paused.then(|| opt_trimmed(reason)).flatten(),
                &now_iso(),
            )?;
            read_snapshot(tx, conv)
        })
    }

    pub fn complete_dispatched_queued_message(&self, run_id: &str) -> AppResult<Option<String>> {
        let Some(run) = opt_trimmed(Some(run_id)) else {
            return Ok(None);
        };
        self.in_tx(|tx| {
            let Some(conv_id) = query_opt(
                tx,
                "SELECT conversation_id FROM queued_messages WHERE dispatched_run_id = ?1 AND status = 'dispatched' LIMIT 1",
                params![run],
                |r| r.col::<String>(0),
            )?
            else {
                return Ok(None);
            };
            tx.execute(
                "UPDATE queued_messages SET status = 'completed', updated_at = ?1 WHERE dispatched_run_id = ?2 AND status = 'dispatched'",
                params![now_iso(), run],
            )
            .db()?;
            Ok(Some(conv_id))
        })
    }

    pub fn recover_orphaned_dispatched_messages(&self) -> AppResult<Vec<QueuedMessage>> {
        self.in_tx(|tx| {
            let now = now_iso();
            let orphan_sql = format!(
                "SELECT q.id, q.conversation_id, q.content, q.attachments_json, q.status,
                        q.dispatched_run_id, q.created_at, q.updated_at
                 FROM queued_messages q LEFT JOIN runs r ON r.run_id = q.dispatched_run_id
                 WHERE (q.status IN ('dispatched', 'awaiting_confirmation') AND r.run_id IS NULL)
                    OR (q.status = 'awaiting_confirmation' AND r.phase IN ('completed', 'failed', 'cancelled', 'interrupted'))
                 ORDER BY q.created_at ASC, q.rowid ASC"
            );
            let orphans = query_vec(tx, &orphan_sql, [], map_queued)?;
            let mut affected = HashSet::new();
            for o in &orphans {
                tx.execute(
                    "UPDATE queued_messages SET status = 'pending', dispatched_run_id = NULL, updated_at = ?1 WHERE id = ?2",
                    params![now, o.id],
                )
                .db()?;
                affected.insert(o.conversation_id.clone());
            }
            for conv_id in &affected {
                upsert_queue_pause(tx, conv_id, true, Some("input_delivery_unconfirmed"), &now)?;
            }

            let finished = query_vec(
                tx,
                "SELECT q.id, q.conversation_id, r.phase FROM queued_messages q
                 INNER JOIN runs r ON r.run_id = q.dispatched_run_id
                 WHERE q.status = 'dispatched' AND r.phase IN ('completed', 'failed', 'cancelled', 'interrupted')",
                [],
                |r| Ok((r.col::<String>(0)?, r.col::<String>(1)?, r.col::<String>(2)?)),
            )?;
            for (qid, conv_id, phase) in finished {
                tx.execute("UPDATE queued_messages SET status = 'completed', updated_at = ?1 WHERE id = ?2", params![now, qid]).db()?;
                if phase != "completed" {
                    let pending: i64 = tx
                        .query_row("SELECT COUNT(*) FROM queued_messages WHERE conversation_id = ?1 AND status = 'pending'", params![conv_id], |r| r.get(0))
                        .db()?;
                    if pending > 0 {
                        upsert_queue_pause(tx, &conv_id, true, Some(&format!("Previous run ended in '{phase}'")), &now)?;
                    }
                }
            }
            Ok(orphans)
        })
    }
}

//! R6 Backend-Persisted Per-Conversation Message Queue (`crates/store/src/message_queue.rs`).

use std::collections::HashSet;

use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row, Transaction};
use uuid::Uuid;

use crate::message_tree::{load_branches, write_branches};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{
    AppError, AppResult, Attachment, MessageNode, MessageQueueSnapshot, MessageRole, QueuedMessage,
    QueuedMessageStatus,
};

fn status_to_db(status: QueuedMessageStatus) -> &'static str {
    match status {
        QueuedMessageStatus::Pending => "pending",
        QueuedMessageStatus::AwaitingConfirmation => "awaiting_confirmation",
        QueuedMessageStatus::Dispatched => "dispatched",
        QueuedMessageStatus::Completed => "completed",
        QueuedMessageStatus::Cancelled => "cancelled",
    }
}

fn status_from_db(raw: &str) -> AppResult<QueuedMessageStatus> {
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

fn parse_queued_row(
    row: &Row<'_>,
) -> rusqlite::Result<(
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    String,
    String,
)> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
    ))
}

fn hydrate_queued_row(
    raw: (
        String,
        String,
        String,
        String,
        String,
        Option<String>,
        String,
        String,
    ),
) -> AppResult<QueuedMessage> {
    let (
        id,
        conversation_id,
        content,
        attachments_json,
        status_str,
        dispatched_run_id,
        created_at,
        updated_at,
    ) = raw;
    let attachments: Vec<Attachment> = serde_json::from_str(&attachments_json)?;
    let status = status_from_db(&status_str)?;
    Ok(QueuedMessage {
        id,
        conversation_id,
        content,
        attachments,
        status,
        dispatched_run_id,
        created_at,
        updated_at,
    })
}

fn read_queue_snapshot_in_tx(
    tx: &Transaction<'_>,
    conversation_id: &str,
) -> AppResult<MessageQueueSnapshot> {
    let pause_row: Option<(i64, Option<String>)> = tx
        .query_row(
            "SELECT paused, pause_reason FROM conversation_queue_state WHERE conversation_id = ?1",
            params![conversation_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .db()?;
    let (paused, pause_reason) = match pause_row {
        Some((flag, reason)) => (flag != 0, reason),
        None => (false, None),
    };

    let mut stmt = tx
        .prepare(
            "SELECT id, conversation_id, content, attachments_json, status,
                    dispatched_run_id, created_at, updated_at
             FROM queued_messages
             WHERE conversation_id = ?1 AND status IN ('pending', 'awaiting_confirmation', 'dispatched')
             ORDER BY created_at ASC, rowid ASC",
        )
        .db()?;
    let rows = stmt
        .query_map(params![conversation_id], parse_queued_row)
        .db()?;
    let mut items = Vec::new();
    for row in rows {
        items.push(hydrate_queued_row(row.db()?)?);
    }

    Ok(MessageQueueSnapshot {
        conversation_id: conversation_id.to_string(),
        paused,
        pause_reason,
        items,
    })
}

impl SqliteStore {
    pub fn list_message_queue(&self, conversation_id: &str) -> AppResult<MessageQueueSnapshot> {
        let clean_conv = conversation_id.trim();
        if clean_conv.is_empty() {
            return Err(AppError::InvalidInput(
                "conversation_id cannot be empty".to_string(),
            ));
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let snap = read_queue_snapshot_in_tx(&tx, clean_conv)?;
        tx.commit().db()?;
        Ok(snap)
    }

    pub fn enqueue_message(
        &self,
        conversation_id: &str,
        content: &str,
        attachments: &[Attachment],
    ) -> AppResult<QueuedMessage> {
        let clean_conv = conversation_id.trim();
        if clean_conv.is_empty() {
            return Err(AppError::InvalidInput(
                "conversation_id cannot be empty".to_string(),
            ));
        }
        let clean_content = content.trim();
        if clean_content.is_empty() && attachments.is_empty() {
            return Err(AppError::InvalidInput(
                "Queued message content or attachments must be provided".to_string(),
            ));
        }
        kernel::validate_message_attachments(attachments)?;

        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let exists: Option<String> = tx
            .query_row(
                "SELECT id FROM conversations WHERE id = ?1",
                params![clean_conv],
                |row| row.get(0),
            )
            .optional()
            .db()?;
        if exists.is_none() {
            return Err(AppError::NotFound(format!(
                "Conversation not found: {clean_conv}"
            )));
        }

        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let attachments_json = serde_json::to_string(attachments)?;
        tx.execute(
            "INSERT INTO queued_messages (
                id, conversation_id, content, attachments_json, status,
                dispatched_run_id, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7)",
            params![
                id,
                clean_conv,
                clean_content,
                attachments_json,
                status_to_db(QueuedMessageStatus::Pending),
                now,
                now,
            ],
        )
        .db()?;
        tx.commit().db()?;

        Ok(QueuedMessage {
            id,
            conversation_id: clean_conv.to_string(),
            content: clean_content.to_string(),
            attachments: attachments.to_vec(),
            status: QueuedMessageStatus::Pending,
            dispatched_run_id: None,
            created_at: now.clone(),
            updated_at: now,
        })
    }

    pub fn update_queued_message(
        &self,
        message_id: &str,
        content: &str,
    ) -> AppResult<QueuedMessage> {
        let clean_id = message_id.trim();
        let clean_content = content.trim();
        if clean_id.is_empty() {
            return Err(AppError::InvalidInput(
                "Queued message id cannot be empty".to_string(),
            ));
        }
        if clean_content.is_empty() {
            return Err(AppError::InvalidInput(
                "Queued message content cannot be empty".to_string(),
            ));
        }

        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let existing_raw = tx
            .query_row(
                "SELECT id, conversation_id, content, attachments_json, status,
                        dispatched_run_id, created_at, updated_at
                 FROM queued_messages WHERE id = ?1",
                params![clean_id],
                parse_queued_row,
            )
            .optional()
            .db()?;
        let mut item = match existing_raw {
            Some(raw) => hydrate_queued_row(raw)?,
            None => {
                return Err(AppError::NotFound(format!(
                    "Queued message not found: {clean_id}"
                )))
            }
        };
        if item.status != QueuedMessageStatus::Pending {
            return Err(AppError::InvalidInput(format!(
                "Cannot edit queued message in status '{}'",
                status_to_db(item.status)
            )));
        }

        let now = Utc::now().to_rfc3339();
        tx.execute(
            "UPDATE queued_messages SET content = ?1, updated_at = ?2 WHERE id = ?3",
            params![clean_content, now, clean_id],
        )
        .db()?;
        tx.commit().db()?;

        item.content = clean_content.to_string();
        item.updated_at = now;
        Ok(item)
    }

    pub fn delete_queued_message(&self, message_id: &str) -> AppResult<Option<String>> {
        let clean_id = message_id.trim();
        if clean_id.is_empty() {
            return Err(AppError::InvalidInput(
                "Queued message id cannot be empty".to_string(),
            ));
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT conversation_id, status FROM queued_messages WHERE id = ?1",
                params![clean_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .db()?;
        let Some((conversation_id, status_str)) = existing else {
            tx.commit().db()?;
            return Ok(None);
        };
        let status = status_from_db(&status_str)?;
        if status != QueuedMessageStatus::Pending {
            return Err(AppError::InvalidInput(format!(
                "Cannot delete queued message in status '{}'",
                status_to_db(status)
            )));
        }
        tx.execute(
            "DELETE FROM queued_messages WHERE id = ?1",
            params![clean_id],
        )
        .db()?;
        // If no pending items remain, clear stale pause state automatically.
        let remaining_pending: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM queued_messages WHERE conversation_id = ?1 AND status = 'pending'",
                params![conversation_id],
                |row| row.get(0),
            )
            .db()?;
        if remaining_pending == 0 {
            let now = Utc::now().to_rfc3339();
            tx.execute(
                "INSERT INTO conversation_queue_state (conversation_id, paused, pause_reason, updated_at)
                 VALUES (?1, 0, NULL, ?2)
                 ON CONFLICT(conversation_id) DO UPDATE SET
                    paused = 0, pause_reason = NULL, updated_at = excluded.updated_at",
                params![conversation_id, now],
            )
            .db()?;
        }
        tx.commit().db()?;
        Ok(Some(conversation_id))
    }

    /// Claims a specified pending draft, or the oldest one for automatic dispatch when the queue is open.
    pub fn claim_queued_message(
        &self,
        conversation_id: &str,
        dispatched_run_id: &str,
        message_id: Option<&str>,
    ) -> AppResult<Option<QueuedMessage>> {
        let clean_conv = conversation_id.trim();
        let clean_run = dispatched_run_id.trim();
        if clean_conv.is_empty() || clean_run.is_empty() {
            return Err(AppError::InvalidInput(
                "dequeue requires non-empty conversation_id and dispatched_run_id".to_string(),
            ));
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let next_raw = tx
            .query_row(
                "SELECT id, conversation_id, content, attachments_json, status,
                        dispatched_run_id, created_at, updated_at
                 FROM queued_messages
                 WHERE conversation_id = ?1 AND status = 'pending'
                   AND ((?2 IS NOT NULL AND id = ?2) OR
                        (?2 IS NULL AND NOT EXISTS (
                           SELECT 1 FROM conversation_queue_state WHERE conversation_id = ?1 AND paused != 0
                        )))
                 ORDER BY created_at ASC, rowid ASC
                 LIMIT 1",
                params![clean_conv, message_id],
                parse_queued_row,
            )
            .optional()
            .db()?;
        let Some(raw) = next_raw else {
            tx.commit().db()?;
            return Ok(None);
        };
        let mut item = hydrate_queued_row(raw)?;
        let status = if message_id.is_some() {
            QueuedMessageStatus::AwaitingConfirmation
        } else {
            QueuedMessageStatus::Dispatched
        };
        let now = Utc::now().to_rfc3339();
        let updated_rows = tx
            .execute(
                "UPDATE queued_messages
                 SET status = ?4, dispatched_run_id = ?1, updated_at = ?2
                 WHERE id = ?3 AND status = 'pending'",
                params![clean_run, now, item.id, status_to_db(status)],
            )
            .db()?;
        if updated_rows == 0 {
            tx.commit().db()?;
            return Ok(None);
        }
        tx.commit().db()?;
        item.status = status;
        item.dispatched_run_id = Some(clean_run.to_string());
        item.updated_at = now;
        Ok(Some(item))
    }

    /// Records all user inputs acknowledged by this model turn, in the order they were sent.
    /// Keeps the running assistant's ID and the parent's selected sibling stable.
    pub fn confirm_run_inputs(
        &self,
        run_id: &str,
        assistant_id: &str,
        queued_ids: &[String],
    ) -> AppResult<bool> {
        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .db()?;
        let (conversation_id, old_parent): (String, String) = tx.query_row(
            "SELECT conversation_id, parent_id FROM message_nodes WHERE id = ?1 AND role = 'assistant'",
            [assistant_id], |row| Ok((row.get(0)?, row.get(1)?)),
        ).db()?;
        let mut parent_branches = load_branches(&tx, &old_parent)?
            .ok_or_else(|| AppError::Storage(format!("Parent message not found: {old_parent}")))?;
        if !parent_branches.contains(assistant_id) {
            return Err(AppError::Storage(
                "Running assistant is missing from its parent's branches".into(),
            ));
        }
        let mut parent = old_parent.clone();
        let mut first = None;
        let now = Utc::now().to_rfc3339();
        for id in queued_ids {
            let raw = tx.query_row(
                "SELECT id, conversation_id, content, attachments_json, status, dispatched_run_id, created_at, updated_at
                 FROM queued_messages WHERE id = ?1 AND conversation_id = ?2 AND dispatched_run_id = ?3",
                params![id, conversation_id, run_id], parse_queued_row,
            ).db()?;
            let item = hydrate_queued_row(raw)?;
            match item.status {
                QueuedMessageStatus::Completed => continue,
                QueuedMessageStatus::AwaitingConfirmation => {}
                QueuedMessageStatus::Pending
                | QueuedMessageStatus::Dispatched
                | QueuedMessageStatus::Cancelled => {
                    return Err(AppError::Storage(
                        "Run input is missing its delivery reservation".into(),
                    ))
                }
            }
            let node = MessageNode {
                id: item.id,
                conversation_id: conversation_id.clone(),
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
            crate::messages::insert_message_node(&tx, &node)?;
            tx.execute(
                "UPDATE queued_messages SET status = 'completed', updated_at = ?1 WHERE id = ?2",
                params![now, node.id],
            )
            .db()?;
            if first.is_none() {
                first = Some(node.id.clone());
            }
            parent = node.id;
        }
        let Some(first) = first else {
            return Ok(false);
        };
        parent_branches.replace(assistant_id, &first);
        write_branches(&tx, &old_parent, &parent_branches)?;
        let mut last_input = load_branches(&tx, &parent)?
            .ok_or_else(|| AppError::Storage(format!("Confirmed input not found: {parent}")))?;
        last_input.attach(assistant_id);
        write_branches(&tx, &parent, &last_input)?;
        tx.execute(
            "UPDATE message_nodes SET parent_id = ?1 WHERE id = ?2",
            params![parent, assistant_id],
        )
        .db()?;
        tx.commit().db()?;
        Ok(true)
    }

    pub fn set_message_queue_paused(
        &self,
        conversation_id: &str,
        paused: bool,
        reason: Option<&str>,
    ) -> AppResult<MessageQueueSnapshot> {
        let clean_conv = conversation_id.trim();
        if clean_conv.is_empty() {
            return Err(AppError::InvalidInput(
                "conversation_id cannot be empty".to_string(),
            ));
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let now = Utc::now().to_rfc3339();
        let clean_reason = if paused {
            reason.map(str::trim).filter(|s| !s.is_empty())
        } else {
            None
        };
        tx.execute(
            "INSERT INTO conversation_queue_state (conversation_id, paused, pause_reason, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(conversation_id) DO UPDATE SET
                paused = excluded.paused,
                pause_reason = excluded.pause_reason,
                updated_at = excluded.updated_at",
            params![clean_conv, if paused { 1_i64 } else { 0_i64 }, clean_reason, now],
        )
        .db()?;
        let snap = read_queue_snapshot_in_tx(&tx, clean_conv)?;
        tx.commit().db()?;
        Ok(snap)
    }

    pub fn complete_dispatched_queued_message(&self, run_id: &str) -> AppResult<Option<String>> {
        let clean_run = run_id.trim();
        if clean_run.is_empty() {
            return Ok(None);
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let conv_id: Option<String> = tx
            .query_row(
                "SELECT conversation_id FROM queued_messages
                 WHERE dispatched_run_id = ?1 AND status = 'dispatched'
                 LIMIT 1",
                params![clean_run],
                |row| row.get(0),
            )
            .optional()
            .db()?;
        let Some(conversation_id) = conv_id else {
            tx.commit().db()?;
            return Ok(None);
        };
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "UPDATE queued_messages
             SET status = 'completed', updated_at = ?1
             WHERE dispatched_run_id = ?2 AND status = 'dispatched'",
            params![now, clean_run],
        )
        .db()?;
        tx.commit().db()?;
        Ok(Some(conversation_id))
    }

    /// Startup R5/R6 invariant check & recovery:
    /// 1. Any `dispatched` queue item with NO corresponding recorded run in `runs` (or NULL
    ///    `dispatched_run_id`) is an invariant defect -> recovered back to `pending`, clearing
    ///    `dispatched_run_id`, and pausing that conversation's queue so nothing is lost or resent silently.
    /// 2. Any `dispatched` queue item whose recorded run is already terminal (`completed`/`failed`/
    ///    `cancelled`/`interrupted`) is finalized to `completed` (and if non-completed with remaining
    ///    pending items, pauses the queue).
    pub fn recover_orphaned_dispatched_messages(&self) -> AppResult<Vec<QueuedMessage>> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let now = Utc::now().to_rfc3339();

        // Step 1: Detect orphaned `dispatched` rows lacking any recorded run in `runs`.
        let mut orphan_stmt = tx
            .prepare(
                "SELECT q.id, q.conversation_id, q.content, q.attachments_json, q.status,
                        q.dispatched_run_id, q.created_at, q.updated_at
                 FROM queued_messages q
                 LEFT JOIN runs r ON r.run_id = q.dispatched_run_id
                 WHERE (q.status IN ('dispatched', 'awaiting_confirmation') AND r.run_id IS NULL)
                    OR (q.status = 'awaiting_confirmation' AND r.phase IN ('completed', 'failed', 'cancelled', 'interrupted'))
                 ORDER BY q.created_at ASC, q.rowid ASC",
            )
            .db()?;
        let orphan_rows = orphan_stmt.query_map([], parse_queued_row).db()?;
        let mut orphans = Vec::new();
        for row in orphan_rows {
            orphans.push(hydrate_queued_row(row.db()?)?);
        }
        drop(orphan_stmt);

        let mut affected_convs: HashSet<String> = HashSet::new();
        for orphan in &orphans {
            tx.execute(
                "UPDATE queued_messages
                 SET status = 'pending', dispatched_run_id = NULL, updated_at = ?1
                 WHERE id = ?2",
                params![now, orphan.id],
            )
            .db()?;
            affected_convs.insert(orphan.conversation_id.clone());
        }
        for conv_id in &affected_convs {
            tx.execute(
                "INSERT INTO conversation_queue_state (conversation_id, paused, pause_reason, updated_at)
                 VALUES (?1, 1, ?2, ?3)
                 ON CONFLICT(conversation_id) DO UPDATE SET
                    paused = 1,
                    pause_reason = excluded.pause_reason,
                    updated_at = excluded.updated_at",
                params![
                    conv_id,
                    "input_delivery_unconfirmed",
                    now,
                ],
            )
            .db()?;
        }

        // Step 2: Finalize any `dispatched` rows whose recorded run already reached a terminal phase.
        let mut terminal_stmt = tx
            .prepare(
                "SELECT q.id, q.conversation_id, r.phase
                 FROM queued_messages q
                 INNER JOIN runs r ON r.run_id = q.dispatched_run_id
                 WHERE q.status = 'dispatched'
                   AND r.phase IN ('completed', 'failed', 'cancelled', 'interrupted')",
            )
            .db()?;
        let terminal_rows = terminal_stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .db()?;
        let mut finished = Vec::new();
        for row in terminal_rows {
            finished.push(row.db()?);
        }
        drop(terminal_stmt);

        for (qid, conv_id, phase) in finished {
            tx.execute(
                "UPDATE queued_messages SET status = 'completed', updated_at = ?1 WHERE id = ?2",
                params![now, qid],
            )
            .db()?;
            if phase != "completed" {
                let pending_count: i64 = tx
                    .query_row(
                        "SELECT COUNT(*) FROM queued_messages WHERE conversation_id = ?1 AND status = 'pending'",
                        params![conv_id],
                        |row| row.get(0),
                    )
                    .db()?;
                if pending_count > 0 {
                    tx.execute(
                        "INSERT INTO conversation_queue_state (conversation_id, paused, pause_reason, updated_at)
                         VALUES (?1, 1, ?2, ?3)
                         ON CONFLICT(conversation_id) DO UPDATE SET
                            paused = 1,
                            pause_reason = excluded.pause_reason,
                            updated_at = excluded.updated_at",
                        params![
                            conv_id,
                            format!("Previous run ended in '{phase}'"),
                            now,
                        ],
                    )
                    .db()?;
                }
            }
        }

        tx.commit().db()?;
        Ok(orphans)
    }
}

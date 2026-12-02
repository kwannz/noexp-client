//! Context edits (CTX-OVF-01, migration v046): pi's `context_edit` in its smallest form. A row
//! moves a message out of, or back into, what the model is sent; the history keeps the message.
//! The latest row for a message wins, and every row raises the conversation's context epoch,
//! as an edit makes the last reported usage stale (pi).
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
//! (`ContextEditEntry` with `replacement: null` and `projectContextEntry` in
//! `packages/coding-agent/src/core/session-manager.ts`.)

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppError, AppResult};

/// Whether the message is out of the model's context: the user muted it, or its latest context
/// edit omits it. Every message read selects `muted_from_context` through this expression.
macro_rules! muted_from_context_sql {
    () => {
        "CASE WHEN muted_from_context <> 0 THEN 1 ELSE COALESCE((SELECT e.omitted FROM context_edits e WHERE e.target_message_id = message_nodes.id ORDER BY e.id DESC LIMIT 1), 0) END"
    };
}
pub(crate) use muted_from_context_sql;

fn append_edit(
    conn: &Connection,
    conversation_id: &str,
    message_id: &str,
    omitted: bool,
    reason: &str,
    run_id: Option<&str>,
) -> AppResult<()> {
    conn.execute(
        "INSERT INTO context_edits (conversation_id, target_message_id, omitted, reason, run_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            conversation_id,
            message_id,
            i64::from(omitted),
            reason,
            run_id,
            Utc::now().to_rfc3339()
        ],
    )
    .db()?;
    crate::request_usage::bump_context_epoch(conn, conversation_id)
}

/// When the user unmutes a message whose latest context edit omits it, a `user` edit returns it,
/// so unmuting means the same thing whichever mechanism took the message out.
pub(crate) fn restore_if_omitted(
    conn: &Connection,
    conversation_id: &str,
    message_id: &str,
) -> AppResult<()> {
    let latest: Option<i64> = conn
        .query_row(
            "SELECT omitted FROM context_edits WHERE target_message_id = ?1 ORDER BY id DESC LIMIT 1",
            params![message_id],
            |row| row.get(0),
        )
        .optional()
        .db()?;
    if latest == Some(1) {
        append_edit(conn, conversation_id, message_id, false, "user", None)?;
    }
    Ok(())
}

impl SqliteStore {
    /// Moves the reply of a run that ended on a context overflow out of what later requests send
    /// (pi `_omitRecoveryAttempt`); the reply stays in the history and can be unmuted.
    pub fn omit_from_context(
        &self,
        conversation_id: &str,
        message_id: &str,
        run_id: &str,
    ) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let owner: Option<String> = tx
            .query_row(
                "SELECT conversation_id FROM message_nodes WHERE id = ?1",
                params![message_id],
                |row| row.get(0),
            )
            .optional()
            .db()?;
        match owner {
            None => {
                return Err(AppError::NotFound(format!(
                    "Message not found: {message_id}"
                )));
            }
            Some(owner) if owner != conversation_id => {
                return Err(AppError::InvalidInput(
                    "Message does not belong to specified conversation".to_string(),
                ));
            }
            Some(_) => {}
        }
        append_edit(
            &tx,
            conversation_id,
            message_id,
            true,
            "context_overflow",
            Some(run_id),
        )?;
        tx.commit().db()
    }
}

//! Per-request gateway usage and the conversation context epoch (CTX-ACCT-01, migration v045).

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppError, AppResult, GatewayReportedUsage, ReportedContext};

/// Marks every usage recorded so far in `conversation_id` as stale: the context it measured
/// changed (a compaction was saved or restored, or a message was muted or unmuted).
pub(crate) fn bump_context_epoch(conn: &Connection, conversation_id: &str) -> AppResult<()> {
    conn.execute(
        "UPDATE conversations SET context_epoch = context_epoch + 1 WHERE id = ?1",
        params![conversation_id],
    )
    .db()?;
    Ok(())
}

impl SqliteStore {
    pub fn context_epoch(&self, conversation_id: &str) -> AppResult<i64> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT context_epoch FROM conversations WHERE id = ?1",
            params![conversation_id],
            |row| row.get(0),
        )
        .optional()
        .db()?
        .ok_or_else(|| AppError::NotFound(format!("Conversation not found: {conversation_id}")))
    }

    pub fn record_request_usage(
        &self,
        conversation_id: &str,
        run_id: &str,
        message_id: &str,
        context_epoch: i64,
        usage: &GatewayReportedUsage,
    ) -> AppResult<()> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO request_usage (
                conversation_id, run_id, message_id, input_tokens, cached_tokens,
                output_tokens, reasoning_tokens, total_tokens, context_epoch, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                conversation_id,
                run_id,
                message_id,
                usage.prompt_tokens,
                usage.cached_tokens,
                usage.completion_tokens,
                usage.reasoning_tokens,
                usage.total_tokens,
                context_epoch,
                Utc::now().to_rfc3339(),
            ],
        )
        .db()?;
        Ok(())
    }

    pub fn reported_context(&self, conversation_id: &str) -> AppResult<Vec<ReportedContext>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT r.message_id, r.input_tokens, r.cached_tokens, r.output_tokens,
                        r.reasoning_tokens, r.total_tokens
                 FROM request_usage r
                 JOIN conversations c ON c.id = r.conversation_id
                 WHERE r.conversation_id = ?1
                   AND r.context_epoch = c.context_epoch
                   AND r.id = (SELECT MAX(id) FROM request_usage WHERE message_id = r.message_id)",
            )
            .db()?;
        let rows = stmt
            .query_map(params![conversation_id], |row| {
                let message_id: String = row.get(0)?;
                let usage = GatewayReportedUsage {
                    prompt_tokens: row.get(1)?,
                    cached_tokens: row.get(2)?,
                    completion_tokens: row.get(3)?,
                    reasoning_tokens: row.get(4)?,
                    total_tokens: row.get(5)?,
                };
                Ok((message_id, usage))
            })
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            let (message_id, usage) = row.db()?;
            if let Some(tokens) = usage.context_tokens() {
                out.push(ReportedContext { message_id, tokens });
            }
        }
        Ok(out)
    }
}

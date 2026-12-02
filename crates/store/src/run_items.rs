//! A run's function calls and tool outputs, kept with their reply (CTX-ITEMS-01, migration v047).

use chrono::Utc;
use rusqlite::{params, params_from_iter, Connection};

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppError, AppResult, RunItem, RunItemRecord, RunItemsByMessage};

/// The summed estimate of `message_id`'s stored run items, which its `token_count` includes.
pub(crate) fn run_items_tokens(conn: &Connection, message_id: &str) -> AppResult<u32> {
    let tokens: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(tokens), 0) FROM run_items WHERE message_id = ?1",
            params![message_id],
            |row| row.get(0),
        )
        .db()?;
    Ok(u32::try_from(tokens.max(0)).unwrap_or(u32::MAX))
}

/// Copies `from`'s run items onto `to` (a reply copied into a fork).
pub(crate) fn copy_run_items(conn: &Connection, from: &str, to: &str) -> AppResult<()> {
    conn.execute(
        "INSERT INTO run_items (message_id, run_id, turn, kind, call_id, name, body, tokens, created_at)
         SELECT ?2, run_id, turn, kind, call_id, name, body, tokens, created_at
         FROM run_items WHERE message_id = ?1 ORDER BY id",
        params![from, to],
    )
    .db()?;
    Ok(())
}

impl SqliteStore {
    pub fn append_run_item(
        &self,
        message_id: &str,
        run_id: &str,
        turn: u32,
        item: &RunItem,
    ) -> AppResult<()> {
        let (kind, name, body) = match item {
            RunItem::FunctionCall {
                name, arguments, ..
            } => ("function_call", Some(name.as_str()), arguments.as_str()),
            RunItem::FunctionCallOutput { output, .. } => {
                ("function_call_output", None, output.as_str())
            }
        };
        let tokens = item.estimated_tokens();
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        tx.execute(
            "INSERT INTO run_items (message_id, run_id, turn, kind, call_id, name, body, tokens, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                message_id,
                run_id,
                turn,
                kind,
                item.call_id(),
                name,
                body,
                tokens,
                Utc::now().to_rfc3339()
            ],
        )
        .db()?;
        tx.execute(
            "UPDATE message_nodes SET token_count = token_count + ?2 WHERE id = ?1",
            params![message_id, tokens],
        )
        .db()?;
        tx.commit().db()?;
        Ok(())
    }

    pub fn run_items(&self, message_ids: &[&str]) -> AppResult<RunItemsByMessage> {
        let mut by_message = RunItemsByMessage::new();
        if message_ids.is_empty() {
            return Ok(by_message);
        }
        let conn = self.lock_read_conn()?;
        // SQLite's default limit is 32,766 bound parameters; a path is read in chunks below it.
        for chunk in message_ids.chunks(500) {
            let placeholders = vec!["?"; chunk.len()].join(", ");
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT message_id, turn, kind, call_id, name, body FROM run_items
                     WHERE message_id IN ({placeholders}) ORDER BY message_id, id"
                ))
                .db()?;
            let rows = stmt
                .query_map(params_from_iter(chunk.iter()), |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, u32>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, String>(5)?,
                    ))
                })
                .db()?;
            for row in rows {
                let (message_id, turn, kind, call_id, name, body) = row.db()?;
                let item = match (kind.as_str(), name) {
                    ("function_call", Some(name)) => RunItem::FunctionCall {
                        call_id,
                        name,
                        arguments: body,
                    },
                    ("function_call_output", _) => RunItem::FunctionCallOutput {
                        call_id,
                        output: body,
                    },
                    _ => {
                        return Err(AppError::Storage(format!(
                            "Run item {call_id} of message {message_id} has kind {kind} without a tool name"
                        )))
                    }
                };
                by_message
                    .entry(message_id)
                    .or_default()
                    .push(RunItemRecord { turn, item });
            }
        }
        Ok(by_message)
    }
}

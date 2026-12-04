//! 职责：管理助手消息关联的工具调用与输出记录（`run_items`，`CTX-ITEMS-01`）及其 Token 累加与分叉复制。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo` 与 `kernel::{RunItem, RunItemRecord, RunItemsByMessage}`。
//! 核心不变量/约束：追加 `run_items` 与递增所属 `message_nodes.token_count` 必须在同一事务内完成；批量查询按 500 条分块以遵守 SQLite 绑定参数上限。

use kernel::{AppError, AppResult, RunItem, RunItemRecord, RunItemsByMessage};
use rusqlite::{params, params_from_iter, Connection};

use crate::repo::{now_iso, query_vec, RowExt};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

pub(crate) fn run_items_tokens(conn: &Connection, message_id: &str) -> AppResult<u32> {
    let tokens: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(tokens), 0) FROM run_items WHERE message_id = ?1",
            params![message_id],
            |r| r.get(0),
        )
        .db()?;
    Ok(u32::try_from(tokens.max(0)).unwrap_or(u32::MAX))
}

pub(crate) fn copy_run_items(conn: &Connection, from: &str, to: &str) -> AppResult<()> {
    conn.execute(
        "INSERT INTO run_items (message_id, run_id, turn, kind, call_id, name, body, tokens, created_at)
         SELECT ?2, run_id, turn, kind, call_id, name, body, tokens, created_at
         FROM run_items WHERE message_id = ?1 ORDER BY id",
        params![from, to],
    )
    .db()
    .map(|_| ())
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
        self.in_tx(|tx| {
            tx.execute(
                "INSERT INTO run_items (message_id, run_id, turn, kind, call_id, name, body, tokens, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![message_id, run_id, turn, kind, item.call_id(), name, body, tokens, now_iso()],
            )
            .db()?;
            tx.execute(
                "UPDATE message_nodes SET token_count = token_count + ?2 WHERE id = ?1",
                params![message_id, tokens],
            )
            .db()
            .map(|_| ())
        })
    }

    pub fn run_items(&self, message_ids: &[&str]) -> AppResult<RunItemsByMessage> {
        let mut by_message = RunItemsByMessage::new();
        if message_ids.is_empty() {
            return Ok(by_message);
        }
        self.with_read(|c| {
            for chunk in message_ids.chunks(500) {
                let sql = format!(
                    "SELECT message_id, turn, kind, call_id, name, body FROM run_items
                     WHERE message_id IN ({}) ORDER BY message_id, id",
                    vec!["?"; chunk.len()].join(", ")
                );
                let rows = query_vec(c, &sql, params_from_iter(chunk.iter()), |r| {
                    let (mid, turn, kind, call_id, name, body): (String, u32, String, String, Option<String>, String) =
                        (r.col(0)?, r.col(1)?, r.col(2)?, r.col(3)?, r.col(4)?, r.col(5)?);
                    let item = match (kind.as_str(), name) {
                        ("function_call", Some(name)) => RunItem::FunctionCall { call_id, name, arguments: body },
                        ("function_call_output", _) => RunItem::FunctionCallOutput { call_id, output: body },
                        _ => return Err(AppError::Storage(format!("Run item {call_id} of message {mid} has kind {kind} without a tool name"))),
                    };
                    Ok((mid, RunItemRecord { turn, item }))
                })?;
                for (mid, rec) in rows {
                    by_message.entry(mid).or_default().push(rec);
                }
            }
            Ok(by_message)
        })
    }
}

//! 职责：管理上下文附属表——工具调用记录（`run_items`）、压缩摘要片段（`compaction_segments`）、网关请求用量（`request_usage`）与卸载引用（`offloaded_refs`）。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo` 与 `kernel` 上下文核算契约类型。
//! 核心不变量/约束：写入或恢复压缩片段递增 `context_epoch`；跨对话查询 `offloaded_refs` 返回一致 `NotFound`；`run_items` 批量查询按 500 条分块。

use kernel::{
    AppError, AppResult, CompactionLevel, CompactionSegment, GatewayReportedUsage,
    LastRequestCache, PromptCacheKey, ReportedContext, RunItem, RunItemRecord, RunItemsByMessage,
    StoredOutput,
};
use rusqlite::{params, params_from_iter, Connection, Row};

use crate::repo::{
    exec_bool, id_or_new, now_iso, opt_trimmed, query_one, query_opt, query_vec, require_non_empty,
    ts_or_now, RowExt, SqliteRepo,
};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const COMPACTION_COLS: &str = "id, conversation_id, level, start_message_id, end_message_id, message_count, original_tokens, compacted_tokens, saved_tokens, summary_text, restored, created_at";

const COMPACTION_REPO: SqliteRepo<CompactionSegment> = SqliteRepo {
    table: "compaction_segments",
    pk: "id",
    cols: COMPACTION_COLS,
    order_by: "created_at ASC, rowid ASC",
    label: "Compaction segment",
    map: map_segment,
};

pub(crate) fn bump_context_epoch(conn: &Connection, conversation_id: &str) -> AppResult<()> {
    conn.execute(
        "UPDATE conversations SET context_epoch = context_epoch + 1 WHERE id = ?1",
        params![conversation_id],
    )
    .db()
    .map(|_| ())
}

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

fn map_segment(row: &Row<'_>) -> AppResult<CompactionSegment> {
    let level = match row.col::<String>(2)?.as_str() {
        "summary" => CompactionLevel::Summary,
        other => {
            return Err(AppError::Storage(format!(
                "Unknown compaction level: {other}"
            )))
        }
    };
    Ok(CompactionSegment {
        id: row.col(0)?,
        conversation_id: row.col(1)?,
        level,
        start_message_id: row.col(3)?,
        end_message_id: row.col(4)?,
        message_count: row.u32_col(5)?,
        original_tokens: row.u32_col(6)?,
        compacted_tokens: row.u32_col(7)?,
        saved_tokens: row.u32_col(8)?,
        summary_text: row.col(9)?,
        restored: row.bool_col(10)?,
        created_at: row.col(11)?,
    })
}

fn map_stored_output(row: &Row<'_>) -> AppResult<StoredOutput> {
    Ok(StoredOutput {
        ref_id: row.col(0)?,
        source: row.col(1)?,
        preview: row.col(2)?,
        content: row.col(3)?,
        total_chars: row.col::<i64>(4)?.max(0) as usize,
        created_at: row.col(5)?,
    })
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
                    "SELECT message_id, turn, kind, call_id, name, body FROM run_items WHERE message_id IN ({}) ORDER BY message_id, id",
                    vec!["?"; chunk.len()].join(", ")
                );
                for (mid, rec) in query_vec(c, &sql, params_from_iter(chunk.iter()), |r| {
                    let (mid, turn, kind, call_id, name, body): (
                        String,
                        u32,
                        String,
                        String,
                        Option<String>,
                        String,
                    ) = (r.col(0)?, r.col(1)?, r.col(2)?, r.col(3)?, r.col(4)?, r.col(5)?);
                    let item = match (kind.as_str(), name) {
                        ("function_call", Some(name)) => {
                            RunItem::FunctionCall { call_id, name, arguments: body }
                        }
                        ("function_call_output", _) => {
                            RunItem::FunctionCallOutput { call_id, output: body }
                        }
                        _ => {
                            return Err(AppError::Storage(format!(
                                "Run item {call_id} of message {mid} has kind {kind} without a tool name"
                            )))
                        }
                    };
                    Ok((mid, RunItemRecord { turn, item }))
                })? {
                    by_message.entry(mid).or_default().push(rec);
                }
            }
            Ok(by_message)
        })
    }

    pub fn list_compaction_segments(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<CompactionSegment>> {
        self.with_read(|c| {
            COMPACTION_REPO.list_where(c, "conversation_id = ?1", params![conversation_id])
        })
    }

    pub fn save_compaction_segment(&self, seg: &CompactionSegment) -> AppResult<CompactionSegment> {
        let now = now_iso();
        let saved_tokens = if seg.saved_tokens > 0 {
            seg.saved_tokens
        } else {
            seg.original_tokens.saturating_sub(seg.compacted_tokens)
        };
        let saved = CompactionSegment {
            id: id_or_new(&seg.id, ""),
            created_at: ts_or_now(&seg.created_at, &now),
            saved_tokens,
            ..seg.clone()
        };
        self.with_conn(|c| {
            c.execute(
                "INSERT OR REPLACE INTO compaction_segments (
                    id, conversation_id, level, start_message_id, end_message_id,
                    message_count, original_tokens, compacted_tokens, saved_tokens,
                    summary_text, restored, created_at
                ) VALUES (?1, ?2, 'summary', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    saved.id,
                    saved.conversation_id,
                    saved.start_message_id,
                    saved.end_message_id,
                    i64::from(saved.message_count),
                    i64::from(saved.original_tokens),
                    i64::from(saved.compacted_tokens),
                    i64::from(saved.saved_tokens),
                    saved.summary_text,
                    i64::from(saved.restored),
                    saved.created_at,
                ],
            )
            .db()?;
            bump_context_epoch(c, &saved.conversation_id)?;
            Ok(saved)
        })
    }

    pub fn set_compaction_segment_restored(
        &self,
        conversation_id: &str,
        segment_id: &str,
        restored: bool,
    ) -> AppResult<CompactionSegment> {
        self.with_conn(|c| {
            if !exec_bool(
                c,
                "UPDATE compaction_segments SET restored = ?1 WHERE id = ?2 AND conversation_id = ?3",
                params![i64::from(restored), segment_id, conversation_id],
            )? {
                return Err(AppError::NotFound(format!("Compaction segment not found: {segment_id}")));
            }
            bump_context_epoch(c, conversation_id)?;
            query_one(
                c,
                &format!("SELECT {COMPACTION_COLS} FROM compaction_segments WHERE id = ?1 AND conversation_id = ?2"),
                params![segment_id, conversation_id],
                || format!("Compaction segment not found: {segment_id}"),
                map_segment,
            )
        })
    }

    pub fn context_epoch(&self, conversation_id: &str) -> AppResult<i64> {
        self.with_read(|c| {
            query_one(
                c,
                "SELECT context_epoch FROM conversations WHERE id = ?1",
                params![conversation_id],
                || format!("Conversation not found: {conversation_id}"),
                |r| r.col(0),
            )
        })
    }

    pub fn record_request_usage(
        &self,
        conversation_id: &str,
        run_id: &str,
        message_id: &str,
        context_epoch: i64,
        usage: &GatewayReportedUsage,
        cache_key: PromptCacheKey,
    ) -> AppResult<()> {
        let key_str = match cache_key {
            PromptCacheKey::NotSent => "not_sent",
            PromptCacheKey::Sent => "sent",
            PromptCacheKey::Rejected => "rejected",
        };
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO request_usage (
                    conversation_id, run_id, message_id, input_tokens, cached_tokens,
                    output_tokens, reasoning_tokens, total_tokens, context_epoch, created_at, prompt_cache_key
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    conversation_id, run_id, message_id, usage.prompt_tokens, usage.cached_tokens,
                    usage.completion_tokens, usage.reasoning_tokens, usage.total_tokens,
                    context_epoch, now_iso(), key_str,
                ],
            )
            .db()
            .map(|_| ())
        })
    }

    pub fn last_request_cache(&self, conversation_id: &str) -> AppResult<Option<LastRequestCache>> {
        self.with_read(|c| {
            query_opt(
                c,
                "SELECT input_tokens, cached_tokens, prompt_cache_key FROM request_usage WHERE conversation_id = ?1 ORDER BY id DESC LIMIT 1",
                params![conversation_id],
                |r| {
                    let cache_key = match r.col::<String>(2)?.as_str() {
                        "not_sent" => PromptCacheKey::NotSent,
                        "sent" => PromptCacheKey::Sent,
                        "rejected" => PromptCacheKey::Rejected,
                        other => {
                            return Err(AppError::Storage(format!(
                                "Unknown prompt cache key state in request_usage: {other}"
                            )))
                        }
                    };
                    Ok(LastRequestCache {
                        input_tokens: r.col(0)?,
                        cached_tokens: r.col(1)?,
                        cache_key,
                    })
                },
            )
        })
    }

    pub fn reported_context(&self, conversation_id: &str) -> AppResult<Vec<ReportedContext>> {
        self.with_read(|c| {
            Ok(query_vec(
                c,
                "SELECT r.message_id, r.input_tokens, r.cached_tokens, r.output_tokens, r.reasoning_tokens, r.total_tokens
                 FROM request_usage r JOIN conversations c ON c.id = r.conversation_id
                 WHERE r.conversation_id = ?1 AND r.context_epoch = c.context_epoch
                   AND r.id = (SELECT MAX(id) FROM request_usage WHERE message_id = r.message_id)",
                params![conversation_id],
                |r| {
                    let usage = GatewayReportedUsage {
                        prompt_tokens: r.col(1)?,
                        cached_tokens: r.col(2)?,
                        completion_tokens: r.col(3)?,
                        reasoning_tokens: r.col(4)?,
                        total_tokens: r.col(5)?,
                    };
                    Ok((r.col::<String>(0)?, usage.context_tokens()))
                },
            )?
            .into_iter()
            .filter_map(|(message_id, tok)| Some(ReportedContext { message_id, tokens: tok? }))
            .collect())
        })
    }

    pub fn save_stored_output_for_conversation(
        &self,
        conversation_id: Option<&str>,
        entry: &StoredOutput,
    ) -> AppResult<StoredOutput> {
        let ref_id = require_non_empty(&entry.ref_id, "StoredOutput ref_id cannot be empty")?;
        let saved = StoredOutput {
            ref_id: ref_id.to_string(),
            created_at: ts_or_now(&entry.created_at, &now_iso()),
            total_chars: if entry.total_chars > 0 {
                entry.total_chars
            } else {
                entry.content.chars().count()
            },
            ..entry.clone()
        };
        let conv_id = opt_trimmed(conversation_id);
        self.with_conn(|c| {
            c.execute(
                "INSERT OR REPLACE INTO offloaded_refs (ref_id, source, preview, content, total_chars, created_at, conversation_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![saved.ref_id, saved.source, saved.preview, saved.content, saved.total_chars as i64, saved.created_at, conv_id],
            )
            .db()?;
            Ok(saved)
        })
    }

    pub fn get_stored_output(&self, ref_id: &str) -> AppResult<StoredOutput> {
        let clean = ref_id.trim();
        if clean.is_empty() {
            return Err(AppError::NotFound(format!(
                "Offloaded ref not found: {clean}"
            )));
        }
        self.with_read(|c| {
            query_one(
                c,
                "SELECT ref_id, source, preview, content, total_chars, created_at FROM offloaded_refs WHERE ref_id = ?1 AND conversation_id IS NULL",
                params![clean],
                || format!("Offloaded ref not found: {clean}"),
                map_stored_output,
            )
        })
    }

    pub fn get_stored_output_for_conversation(
        &self,
        conversation_id: &str,
        ref_id: &str,
    ) -> AppResult<StoredOutput> {
        let (conv, clean) = (conversation_id.trim(), ref_id.trim());
        if conv.is_empty() || clean.is_empty() {
            return Err(AppError::NotFound(format!(
                "Offloaded ref not found: {clean}"
            )));
        }
        self.with_read(|c| {
            query_one(
                c,
                "SELECT ref_id, source, preview, content, total_chars, created_at FROM offloaded_refs WHERE ref_id = ?1 AND conversation_id = ?2",
                params![clean, conv],
                || format!("Offloaded ref not found: {clean}"),
                map_stored_output,
            )
        })
    }

    pub fn count_stored_outputs_for_conversation(&self, conversation_id: &str) -> AppResult<usize> {
        let Some(conv) = opt_trimmed(Some(conversation_id)) else {
            return Ok(0);
        };
        self.with_read(|c| {
            let count: i64 = c
                .query_row(
                    "SELECT COUNT(*) FROM offloaded_refs WHERE conversation_id = ?1",
                    params![conv],
                    |r| r.get(0),
                )
                .db()?;
            Ok(count.max(0) as usize)
        })
    }
}

#[cfg(test)]
mod test_ext {
    use super::*;
    impl SqliteStore {
        pub(crate) fn count_stored_outputs(&self) -> AppResult<usize> {
            self.with_conn(|c| {
                Ok(
                    c.query_row::<i64, _, _>("SELECT COUNT(*) FROM offloaded_refs", [], |r| {
                        r.get(0)
                    })
                    .db()?
                    .max(0) as usize,
                )
            })
        }
    }
}

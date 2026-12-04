//! 职责：管理每次网关请求的真实 Token 核算记录（`request_usage`）与对话上下文纪元（`context_epoch`，`CTX-ACCT-01`）。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo` 与 `kernel::{GatewayReportedUsage, LastRequestCache, PromptCacheKey, ReportedContext}`。
//! 核心不变量/约束：仅与当前 `conversations.context_epoch` 一致的请求记录参与活跃上下文宽度计算；缓存命中统计读取最近一次请求快照。

use kernel::{
    AppError, AppResult, GatewayReportedUsage, LastRequestCache, PromptCacheKey, ReportedContext,
};
use rusqlite::{params, Connection};

use crate::repo::{now_iso, query_one, query_opt, query_vec, RowExt};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

pub(crate) fn bump_context_epoch(conn: &Connection, conversation_id: &str) -> AppResult<()> {
    conn.execute(
        "UPDATE conversations SET context_epoch = context_epoch + 1 WHERE id = ?1",
        params![conversation_id],
    )
    .db()
    .map(|_| ())
}

fn cache_key_text(cache_key: PromptCacheKey) -> &'static str {
    match cache_key {
        PromptCacheKey::NotSent => "not_sent",
        PromptCacheKey::Sent => "sent",
        PromptCacheKey::Rejected => "rejected",
    }
}

impl SqliteStore {
    pub fn context_epoch(&self, conversation_id: &str) -> AppResult<i64> {
        self.with_conn(|c| {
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
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO request_usage (
                    conversation_id, run_id, message_id, input_tokens, cached_tokens,
                    output_tokens, reasoning_tokens, total_tokens, context_epoch, created_at, prompt_cache_key
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    conversation_id, run_id, message_id, usage.prompt_tokens, usage.cached_tokens,
                    usage.completion_tokens, usage.reasoning_tokens, usage.total_tokens,
                    context_epoch, now_iso(), cache_key_text(cache_key),
                ],
            )
            .db()
            .map(|_| ())
        })
    }

    pub fn last_request_cache(&self, conversation_id: &str) -> AppResult<Option<LastRequestCache>> {
        self.with_conn(|c| {
            query_opt(
                c,
                "SELECT input_tokens, cached_tokens, prompt_cache_key FROM request_usage
                 WHERE conversation_id = ?1 ORDER BY id DESC LIMIT 1",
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
        self.with_conn(|c| {
            let rows = query_vec(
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
            )?;
            Ok(rows
                .into_iter()
                .filter_map(|(message_id, tok)| Some(ReportedContext { message_id, tokens: tok? }))
                .collect())
        })
    }
}

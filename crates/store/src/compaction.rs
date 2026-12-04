//! 职责：管理上下文压缩摘要片段（`compaction_segments`）持久化与恢复状态切换。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo`、`crate::request_usage::bump_context_epoch` 与 `kernel::CompactionSegment`。
//! 核心不变量/约束：每次写入或恢复压缩片段必须递增对话 `context_epoch`，使旧上下文预算快照自动失效。

use kernel::{AppError, AppResult, CompactionLevel, CompactionSegment};
use rusqlite::{params, Row};

use crate::repo::{exec_bool, id_or_new, now_iso, query_one, ts_or_now, RowExt, SqliteRepo};
use crate::request_usage::bump_context_epoch;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const COLS: &str = "id, conversation_id, level, start_message_id, end_message_id, message_count, original_tokens, compacted_tokens, saved_tokens, summary_text, restored, created_at";

const REPO: SqliteRepo<CompactionSegment> = SqliteRepo {
    table: "compaction_segments",
    pk: "id",
    cols: COLS,
    order_by: "created_at ASC, rowid ASC",
    label: "Compaction segment",
    map: map_segment,
};

fn parse_level(raw: &str) -> AppResult<CompactionLevel> {
    match raw {
        "summary" => Ok(CompactionLevel::Summary),
        other => Err(AppError::Storage(format!(
            "Unknown compaction level: {other}"
        ))),
    }
}

fn map_segment(row: &Row<'_>) -> AppResult<CompactionSegment> {
    Ok(CompactionSegment {
        id: row.col(0)?,
        conversation_id: row.col(1)?,
        level: parse_level(&row.col::<String>(2)?)?,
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

impl SqliteStore {
    pub fn list_compaction_segments(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<CompactionSegment>> {
        self.with_conn(|c| REPO.list_where(c, "conversation_id = ?1", params![conversation_id]))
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
            let sql = format!("SELECT {COLS} FROM compaction_segments WHERE id = ?1 AND conversation_id = ?2");
            query_one(c, &sql, params![segment_id, conversation_id], || format!("Compaction segment not found: {segment_id}"), map_segment)
        })
    }
}

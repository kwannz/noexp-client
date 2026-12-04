//! 职责：管理超大工具输出卸载引用（`offloaded_refs`）的按对话物理隔离读写与统计。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo` 与 `kernel::StoredOutput`。
//! 核心不变量/约束：跨对话引用查询一律返回相同 `NotFound`（`P1`/`M3` 零侧信道泄漏）。

use kernel::{AppError, AppResult, StoredOutput};
use rusqlite::{params, Row};

use crate::repo::{now_iso, opt_trimmed, query_one, require_non_empty, ts_or_now, RowExt};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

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
    pub fn save_stored_output_for_conversation(
        &self,
        conversation_id: Option<&str>,
        entry: &StoredOutput,
    ) -> AppResult<StoredOutput> {
        let ref_id = require_non_empty(&entry.ref_id, "StoredOutput ref_id cannot be empty")?;
        let now = now_iso();
        let total_chars = if entry.total_chars > 0 {
            entry.total_chars
        } else {
            entry.content.chars().count()
        };
        let saved = StoredOutput {
            ref_id: ref_id.to_string(),
            created_at: ts_or_now(&entry.created_at, &now),
            total_chars,
            ..entry.clone()
        };
        let conv_id = opt_trimmed(conversation_id);
        self.with_conn(|c| {
            c.execute(
                "INSERT OR REPLACE INTO offloaded_refs (
                    ref_id, source, preview, content, total_chars, created_at, conversation_id
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    saved.ref_id,
                    saved.source,
                    saved.preview,
                    saved.content,
                    saved.total_chars as i64,
                    saved.created_at,
                    conv_id
                ],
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
        self.with_conn(|c| {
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
        self.with_conn(|c| {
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
        self.with_conn(|c| {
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
                let count: i64 = c
                    .query_row("SELECT COUNT(*) FROM offloaded_refs", [], |r| r.get(0))
                    .db()?;
                Ok(count.max(0) as usize)
            })
        }
    }
}

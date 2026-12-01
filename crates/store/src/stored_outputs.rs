//! SQLite persistence for stored tool outputs (`offloaded_refs`).

use chrono::Utc;
use rusqlite::{params, OptionalExtension};

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppError, AppResult, OffloadedRef};

impl SqliteStore {

    pub fn save_offloaded_ref(&self, entry: &OffloadedRef) -> AppResult<OffloadedRef> {
        self.save_offloaded_ref_for_conversation(None, entry)
    }

    pub fn save_offloaded_ref_for_conversation(
        &self,
        conversation_id: Option<&str>,
        entry: &OffloadedRef,
    ) -> AppResult<OffloadedRef> {
        if entry.ref_id.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "OffloadedRef ref_id cannot be empty".to_string(),
            ));
        }
        let created_at = if entry.created_at.trim().is_empty() {
            Utc::now().to_rfc3339()
        } else {
            entry.created_at.clone()
        };
        let total_chars = if entry.total_chars > 0 {
            entry.total_chars
        } else {
            entry.content.chars().count()
        };
        let saved = OffloadedRef {
            ref_id: entry.ref_id.trim().to_string(),
            source: entry.source.clone(),
            preview: entry.preview.clone(),
            content: entry.content.clone(),
            total_chars,
            created_at,
        };
        let conv_id = conversation_id
            .map(str::trim)
            .filter(|id| !id.is_empty());
        let conn = self.lock_conn()?;
        conn.execute(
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
                conv_id,
            ],
        )
        .db()?;
        Ok(saved)
    }

    pub fn get_offloaded_ref(&self, ref_id: &str) -> AppResult<OffloadedRef> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT ref_id, source, preview, content, total_chars, created_at
             FROM offloaded_refs WHERE ref_id = ?1",
            params![ref_id],
            |row| {
                let total_chars_i64: i64 = row.get(4)?;
                Ok(OffloadedRef {
                    ref_id: row.get(0)?,
                    source: row.get(1)?,
                    preview: row.get(2)?,
                    content: row.get(3)?,
                    total_chars: total_chars_i64.max(0) as usize,
                    created_at: row.get(5)?,
                })
            },
        )
        .optional().db()?
        .ok_or_else(|| AppError::NotFound(format!("Offloaded ref not found: {ref_id}")))
    }

    pub fn count_offloaded_refs(&self) -> AppResult<usize> {
        let conn = self.lock_conn()?;
        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM offloaded_refs", [], |row| row.get(0)).db()?;
        Ok(count.max(0) as usize)
    }
}

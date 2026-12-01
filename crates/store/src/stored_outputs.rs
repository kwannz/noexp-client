//! SQLite persistence for stored tool outputs (`offloaded_refs`).

use chrono::Utc;
use rusqlite::{params, OptionalExtension};

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppError, AppResult, StoredOutput};

impl SqliteStore {

    pub fn save_stored_output(&self, entry: &StoredOutput) -> AppResult<StoredOutput> {
        self.save_stored_output_for_conversation(None, entry)
    }

    pub fn save_stored_output_for_conversation(
        &self,
        conversation_id: Option<&str>,
        entry: &StoredOutput,
    ) -> AppResult<StoredOutput> {
        if entry.ref_id.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "StoredOutput ref_id cannot be empty".to_string(),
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
        let saved = StoredOutput {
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

    /// Fetches a standalone (non-conversation-owned) stored output (`conversation_id IS NULL`).
    /// Conversation-owned rows MUST be fetched via `get_stored_output_for_conversation` so
    /// omitting `conversation_id` can never bypass P1 conversation ownership isolation.
    pub fn get_stored_output(&self, ref_id: &str) -> AppResult<StoredOutput> {
        let clean_ref = ref_id.trim();
        if clean_ref.is_empty() {
            return Err(AppError::NotFound(format!(
                "Offloaded ref not found: {clean_ref}"
            )));
        }
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT ref_id, source, preview, content, total_chars, created_at
             FROM offloaded_refs WHERE ref_id = ?1 AND conversation_id IS NULL",
            params![clean_ref],
            |row| {
                let total_chars_i64: i64 = row.get(4)?;
                Ok(StoredOutput {
                    ref_id: row.get(0)?,
                    source: row.get(1)?,
                    preview: row.get(2)?,
                    content: row.get(3)?,
                    total_chars: total_chars_i64.max(0) as usize,
                    created_at: row.get(5)?,
                })
            },
        )
        .optional()
        .db()?
        .ok_or_else(|| AppError::NotFound(format!("Offloaded ref not found: {clean_ref}")))
    }

    /// Fetches a stored output strictly owned by `conversation_id` (P1 / M3 isolation).
    /// Missing refs and refs owned by a different conversation both return identical
    /// `AppError::NotFound` (`STO-404`) so cross-conversation existence is never leaked.
    pub fn get_stored_output_for_conversation(
        &self,
        conversation_id: &str,
        ref_id: &str,
    ) -> AppResult<StoredOutput> {
        let clean_conv = conversation_id.trim();
        let clean_ref = ref_id.trim();
        if clean_conv.is_empty() || clean_ref.is_empty() {
            return Err(AppError::NotFound(format!(
                "Offloaded ref not found: {clean_ref}"
            )));
        }
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT ref_id, source, preview, content, total_chars, created_at
             FROM offloaded_refs WHERE ref_id = ?1 AND conversation_id = ?2",
            params![clean_ref, clean_conv],
            |row| {
                let total_chars_i64: i64 = row.get(4)?;
                Ok(StoredOutput {
                    ref_id: row.get(0)?,
                    source: row.get(1)?,
                    preview: row.get(2)?,
                    content: row.get(3)?,
                    total_chars: total_chars_i64.max(0) as usize,
                    created_at: row.get(5)?,
                })
            },
        )
        .optional()
        .db()?
        .ok_or_else(|| AppError::NotFound(format!("Offloaded ref not found: {clean_ref}")))
    }

    pub fn count_stored_outputs(&self) -> AppResult<usize> {
        let conn = self.lock_conn()?;
        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM offloaded_refs", [], |row| row.get(0)).db()?;
        Ok(count.max(0) as usize)
    }

    pub fn count_stored_outputs_for_conversation(&self, conversation_id: &str) -> AppResult<usize> {
        let clean_conv = conversation_id.trim();
        if clean_conv.is_empty() {
            return Ok(0);
        }
        let conn = self.lock_conn()?;
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM offloaded_refs WHERE conversation_id = ?1",
                params![clean_conv],
                |row| row.get(0),
            )
            .db()?;
        Ok(count.max(0) as usize)
    }
}

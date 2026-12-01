use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use kernel::{AppError, AppResult};
use kernel::{OffloadedRef, SshHostConfig};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

impl SqliteStore {
    // --- Offloaded Refs Store ---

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

    pub fn get_offloaded_ref_for_conversation(
        &self,
        ref_id: &str,
        conversation_id: &str,
    ) -> AppResult<OffloadedRef> {
        let conn = self.lock_conn()?;
        let row_opt: Option<(OffloadedRef, Option<String>)> = conn
            .query_row(
                "SELECT ref_id, source, preview, content, total_chars, created_at, conversation_id
                 FROM offloaded_refs WHERE ref_id = ?1",
                params![ref_id],
                |row| {
                    let total_chars_i64: i64 = row.get(4)?;
                    let owner: Option<String> = row.get(6)?;
                    Ok((
                        OffloadedRef {
                            ref_id: row.get(0)?,
                            source: row.get(1)?,
                            preview: row.get(2)?,
                            content: row.get(3)?,
                            total_chars: total_chars_i64.max(0) as usize,
                            created_at: row.get(5)?,
                        },
                        owner,
                    ))
                },
            )
            .optional()
            .db()?;

        let Some((entry, owner_opt)) = row_opt else {
            return Err(AppError::NotFound(format!(
                "Offloaded ref not found: {ref_id}"
            )));
        };
        if let Some(owner) = owner_opt.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if owner != conversation_id.trim() {
                return Err(AppError::coded(
                    "GRD-045",
                    kernel::ErrorClass::UserFixable,
                    format!(
                        "Stored output '{ref_id}' belongs to another conversation and cannot be accessed here"
                    ),
                ));
            }
        }
        Ok(entry)
    }

    pub fn count_offloaded_refs(&self) -> AppResult<usize> {
        let conn = self.lock_conn()?;
        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM offloaded_refs", [], |row| row.get(0)).db()?;
        Ok(count.max(0) as usize)
    }

    // --- SSH Host Configs CRUD (Section 6.8: OpenSSH alias-only, never stores live status) ---

    pub fn list_ssh_profiles(&self) -> AppResult<Vec<SshHostConfig>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, alias, label, read_only_mode, updated_at
                 FROM ssh_hosts
                 ORDER BY label ASC, id ASC",
            )
            .db()?;
        let rows = stmt.query_map([], row_to_ssh_host).db()?;
        let mut hosts = Vec::new();
        for row in rows {
            hosts.push(row.db()?);
        }
        Ok(hosts)
    }

    pub fn get_ssh_profile(&self, profile_id: &str) -> AppResult<SshHostConfig> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT id, alias, label, read_only_mode, updated_at
             FROM ssh_hosts WHERE id = ?1",
            params![profile_id],
            row_to_ssh_host,
        )
        .optional()
        .db()?
        .ok_or_else(|| AppError::NotFound(format!("SSH host not found: {profile_id}")))
    }

    pub fn save_ssh_profile(&self, profile: &SshHostConfig) -> AppResult<SshHostConfig> {
        let alias = profile.alias.trim();
        if alias.is_empty() {
            return Err(AppError::InvalidInput(
                "SSH host alias cannot be empty".to_string(),
            ));
        }
        if alias.starts_with('-') || alias.chars().any(char::is_whitespace) {
            return Err(AppError::InvalidInput(
                "SSH host alias must not start with '-' or contain whitespace".to_string(),
            ));
        }
        let id = if profile.id.trim().is_empty() {
            Uuid::new_v4().to_string()
        } else {
            profile.id.trim().to_string()
        };
        let label = if profile.label.trim().is_empty() {
            alias.to_string()
        } else {
            profile.label.trim().to_string()
        };
        let saved = SshHostConfig {
            id,
            alias: alias.to_string(),
            label,
            read_only_mode: profile.read_only_mode,
            updated_at: Utc::now().to_rfc3339(),
        };

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR REPLACE INTO ssh_hosts (
                id, alias, label, read_only_mode, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                saved.id,
                saved.alias,
                saved.label,
                if saved.read_only_mode { 1_i64 } else { 0_i64 },
                saved.updated_at,
            ],
        )
        .db()?;
        Ok(saved)
    }

    pub fn delete_ssh_profile(&self, profile_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute("DELETE FROM ssh_hosts WHERE id = ?1", params![profile_id])
            .db()?;
        Ok(affected > 0)
    }
}

fn row_to_ssh_host(row: &Row<'_>) -> rusqlite::Result<SshHostConfig> {
    let ro: i64 = row.get(3)?;
    Ok(SshHostConfig {
        id: row.get(0)?,
        alias: row.get(1)?,
        label: row.get(2)?,
        read_only_mode: ro != 0,
        updated_at: row.get(4)?,
    })
}

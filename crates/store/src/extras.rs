use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use kernel::{AppError, AppResult};
use kernel::{OffloadedRef, SshProfile, SshStatus};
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

    pub fn count_offloaded_refs(&self) -> AppResult<usize> {
        let conn = self.lock_conn()?;
        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM offloaded_refs", [], |row| row.get(0)).db()?;
        Ok(count.max(0) as usize)
    }

    // --- SSH Profiles CRUD ---

    pub fn list_ssh_profiles(&self) -> AppResult<Vec<SshProfile>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, label, host, port, username, identity_file,
                    read_only_mode, status, last_error, updated_at
             FROM ssh_profiles
             ORDER BY label ASC, id ASC",
        ).db()?;
        let rows = stmt.query_map([], row_to_raw_ssh_profile).db()?;
        let mut profiles = Vec::new();
        for row in rows {
            profiles.push(raw_ssh_to_profile(row.db()?)?);
        }
        Ok(profiles)
    }

    pub fn get_ssh_profile(&self, profile_id: &str) -> AppResult<SshProfile> {
        let conn = self.lock_conn()?;
        let raw = conn
            .query_row(
                "SELECT id, label, host, port, username, identity_file,
                        read_only_mode, status, last_error, updated_at
                 FROM ssh_profiles WHERE id = ?1",
                params![profile_id],
                row_to_raw_ssh_profile,
            )
            .optional().db()?
            .ok_or_else(|| AppError::NotFound(format!("SSH profile not found: {profile_id}")))?;
        raw_ssh_to_profile(raw)
    }

    pub fn save_ssh_profile(&self, profile: &SshProfile) -> AppResult<SshProfile> {
        let host = profile.host.trim();
        let username = profile.username.trim();
        if host.is_empty() {
            return Err(AppError::InvalidInput("SSH host cannot be empty".to_string()));
        }
        if username.is_empty() {
            return Err(AppError::InvalidInput(
                "SSH username cannot be empty".to_string(),
            ));
        }
        if profile.port == 0 {
            return Err(AppError::InvalidInput(
                "SSH port must be between 1 and 65535".to_string(),
            ));
        }
        let id = if profile.id.trim().is_empty() {
            Uuid::new_v4().to_string()
        } else {
            profile.id.trim().to_string()
        };
        let label = if profile.label.trim().is_empty() {
            format!("{username}@{host}")
        } else {
            profile.label.trim().to_string()
        };
        let identity_file = profile
            .identity_file
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let now = Utc::now().to_rfc3339();

        let saved = SshProfile {
            id,
            label,
            host: host.to_string(),
            port: profile.port,
            username: username.to_string(),
            identity_file,
            read_only_mode: profile.read_only_mode,
            status: profile.status,
            last_error: profile.last_error.clone(),
            updated_at: now,
        };

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR REPLACE INTO ssh_profiles (
                id, label, host, port, username, identity_file,
                read_only_mode, status, last_error, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                saved.id,
                saved.label,
                saved.host,
                i64::from(saved.port),
                saved.username,
                saved.identity_file,
                if saved.read_only_mode { 1_i64 } else { 0_i64 },
                saved.status.as_str(),
                saved.last_error,
                saved.updated_at,
            ],
        ).db()?;
        Ok(saved)
    }

    pub fn update_ssh_profile_status(
        &self,
        profile_id: &str,
        status: SshStatus,
        read_only_mode: Option<bool>,
        last_error: Option<&str>,
    ) -> AppResult<SshProfile> {
        let mut profile = self.get_ssh_profile(profile_id)?;
        profile.status = status;
        if let Some(ro) = read_only_mode {
            profile.read_only_mode = ro;
        }
        profile.last_error = last_error.map(ToString::to_string);
        self.save_ssh_profile(&profile)
    }

    pub fn delete_ssh_profile(&self, profile_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn.execute(
            "DELETE FROM ssh_profiles WHERE id = ?1",
            params![profile_id],
        ).db()?;
        Ok(affected > 0)
    }
}

struct RawSshProfileRow {
    id: String,
    label: String,
    host: String,
    port: i64,
    username: String,
    identity_file: Option<String>,
    read_only_mode: i64,
    status: String,
    last_error: Option<String>,
    updated_at: String,
}

fn row_to_raw_ssh_profile(row: &Row<'_>) -> rusqlite::Result<RawSshProfileRow> {
    Ok(RawSshProfileRow {
        id: row.get(0)?,
        label: row.get(1)?,
        host: row.get(2)?,
        port: row.get(3)?,
        username: row.get(4)?,
        identity_file: row.get(5)?,
        read_only_mode: row.get(6)?,
        status: row.get(7)?,
        last_error: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

fn raw_ssh_to_profile(raw: RawSshProfileRow) -> AppResult<SshProfile> {
    Ok(SshProfile {
        id: raw.id,
        label: raw.label,
        host: raw.host,
        port: u16::try_from(raw.port).unwrap_or(22),
        username: raw.username,
        identity_file: raw.identity_file,
        read_only_mode: raw.read_only_mode != 0,
        status: SshStatus::parse(&raw.status)?,
        last_error: raw.last_error,
        updated_at: raw.updated_at,
    })
}

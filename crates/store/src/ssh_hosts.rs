//! SQLite persistence for OpenSSH alias-only host configs (`ssh_hosts`).

use chrono::Utc;
use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppError, AppResult, SshHostConfig};

impl SqliteStore {
    pub fn list_ssh_profiles(&self) -> AppResult<Vec<SshHostConfig>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, alias, label, read_only_mode, updated_at, remote_dir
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
            "SELECT id, alias, label, read_only_mode, updated_at, remote_dir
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
            remote_dir: profile.remote_dir.clone(),
        };

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR REPLACE INTO ssh_hosts (
                id, alias, label, read_only_mode, updated_at, remote_dir
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                saved.id,
                saved.alias,
                saved.label,
                if saved.read_only_mode { 1_i64 } else { 0_i64 },
                saved.updated_at,
                saved.remote_dir,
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
        remote_dir: row.get(5)?,
    })
}

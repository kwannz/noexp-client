//! 职责：管理仅存储 OpenSSH 别名配置（`ssh_hosts`）的 SQLite 持久化。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo::SqliteRepo` 与 `kernel::SshHostConfig`。
//! 核心不变量/约束：严禁存储任何 SSH 密码或私钥；别名禁止为空、以 `-` 开头或包含空白字符。

use kernel::{AppError, AppResult, SshHostConfig};
use rusqlite::{params, Row};

use crate::repo::{id_or_new, now_iso, require_non_empty, RowExt, SqliteRepo};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const REPO: SqliteRepo<SshHostConfig> = SqliteRepo {
    table: "ssh_hosts",
    pk: "id",
    cols: "id, alias, label, read_only_mode, updated_at, remote_dir",
    order_by: "label ASC, id ASC",
    label: "SSH host",
    map: map_ssh_host,
};

fn map_ssh_host(row: &Row<'_>) -> AppResult<SshHostConfig> {
    Ok(SshHostConfig {
        id: row.col(0)?,
        alias: row.col(1)?,
        label: row.col(2)?,
        read_only_mode: row.bool_col(3)?,
        updated_at: row.col(4)?,
        remote_dir: row.col(5)?,
    })
}

impl SqliteStore {
    pub fn list_ssh_profiles(&self) -> AppResult<Vec<SshHostConfig>> {
        self.with_conn(|c| REPO.list(c))
    }

    pub fn get_ssh_profile(&self, profile_id: &str) -> AppResult<SshHostConfig> {
        self.with_conn(|c| REPO.get(c, profile_id))
    }

    pub fn save_ssh_profile(&self, profile: &SshHostConfig) -> AppResult<SshHostConfig> {
        let alias = require_non_empty(&profile.alias, "SSH host alias cannot be empty")?;
        if alias.starts_with('-') || alias.chars().any(char::is_whitespace) {
            return Err(AppError::InvalidInput(
                "SSH host alias must not start with '-' or contain whitespace".into(),
            ));
        }
        let label = if profile.label.trim().is_empty() {
            alias
        } else {
            profile.label.trim()
        };
        let saved = SshHostConfig {
            id: id_or_new(&profile.id, ""),
            alias: alias.to_string(),
            label: label.to_string(),
            read_only_mode: profile.read_only_mode,
            updated_at: now_iso(),
            remote_dir: profile.remote_dir.clone(),
        };
        self.with_conn(|c| {
            c.execute(
                "INSERT OR REPLACE INTO ssh_hosts (id, alias, label, read_only_mode, updated_at, remote_dir)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![saved.id, saved.alias, saved.label, i64::from(saved.read_only_mode), saved.updated_at, saved.remote_dir],
            )
            .db()?;
            Ok(saved)
        })
    }

    pub fn delete_ssh_profile(&self, profile_id: &str) -> AppResult<bool> {
        self.with_conn(|c| REPO.delete(c, profile_id))
    }
}

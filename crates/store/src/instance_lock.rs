use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use kernel::{AppError, AppResult};

pub const LOCK_FILE_NAME: &str = "noexp.lock";
pub const DEFAULT_APP_IDENTIFIER: &str = "ai.noexp.workspace";
pub const DEFAULT_DB_FILE_NAME: &str = "noexp_workspace.db";
pub const LEGACY_APP_IDENTIFIER: &str = "ai.prism.workspace";
pub const LEGACY_DB_FILE_NAME: &str = "prism_workspace.db";

/// Process-exclusive non-blocking OS file lock ensuring only one shell (`desktop` or `server`)
/// operates on a given data directory at a time.
///
/// The OS automatically releases the lock when this guard is dropped or the process exits.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
    path: PathBuf,
}

#[allow(unused_variables)]
fn resolve_data_dir_for_identifier(
    identifier: &str,
    home: Option<&str>,
    xdg_data_home: Option<&str>,
    appdata: Option<&str>,
) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(h) = home.map(str::trim).filter(|s| !s.is_empty()) {
            return PathBuf::from(h)
                .join("Library")
                .join("Application Support")
                .join(identifier);
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(dir) = appdata.map(str::trim).filter(|s| !s.is_empty()) {
            return PathBuf::from(dir).join(identifier);
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = xdg_data_home.map(str::trim).filter(|s| !s.is_empty()) {
            return PathBuf::from(xdg).join(identifier);
        }
        if let Some(h) = home.map(str::trim).filter(|s| !s.is_empty()) {
            return PathBuf::from(h)
                .join(".local")
                .join("share")
                .join(identifier);
        }
    }
    PathBuf::from(".")
}

impl InstanceLock {
    /// Returns the default OS application data directory aligned with Tauri's `app_data_dir()`
    /// (`ai.noexp.workspace`) so zero-arg `desktop` and `server` shells share the same DB and lock.
    pub fn default_data_dir() -> PathBuf {
        let home = std::env::var("HOME").ok();
        let xdg = std::env::var("XDG_DATA_HOME").ok();
        let appdata = std::env::var("APPDATA").ok();
        resolve_data_dir_for_identifier(
            DEFAULT_APP_IDENTIFIER,
            home.as_deref(),
            xdg.as_deref(),
            appdata.as_deref(),
        )
    }

    /// Returns the legacy OS application data directory (`ai.prism.workspace`) used before A-12 rename.
    pub fn legacy_data_dir() -> PathBuf {
        let home = std::env::var("HOME").ok();
        let xdg = std::env::var("XDG_DATA_HOME").ok();
        let appdata = std::env::var("APPDATA").ok();
        resolve_data_dir_for_identifier(
            LEGACY_APP_IDENTIFIER,
            home.as_deref(),
            xdg.as_deref(),
            appdata.as_deref(),
        )
    }

    /// Returns the default SQLite database path inside `default_data_dir()`.
    pub fn default_db_path() -> PathBuf {
        Self::default_data_dir().join(DEFAULT_DB_FILE_NAME)
    }

    /// Automatically migrates a legacy `ai.prism.workspace/prism_workspace.db` (or same-dir
    /// `prism_workspace.db`) into `target_data_dir/noexp_workspace.db` once, preserving the
    /// legacy file intact as a backup (A-12).
    pub fn migrate_legacy_data_if_needed(
        target_data_dir: impl AsRef<Path>,
        legacy_data_dir: impl AsRef<Path>,
    ) -> AppResult<bool> {
        let target_dir = target_data_dir.as_ref();
        let target_db = target_dir.join(DEFAULT_DB_FILE_NAME);
        if target_db.exists() {
            return Ok(false);
        }

        let legacy_in_legacy_dir = legacy_data_dir.as_ref().join(LEGACY_DB_FILE_NAME);
        let legacy_in_target_dir = target_dir.join(LEGACY_DB_FILE_NAME);
        let source_db = if legacy_in_legacy_dir.exists() {
            legacy_in_legacy_dir
        } else if legacy_in_target_dir.exists() {
            legacy_in_target_dir
        } else {
            return Ok(false);
        };

        fs::create_dir_all(target_dir).map_err(|err| {
            AppError::Storage(format!(
                "Failed to create target data directory '{}' during legacy migration: {err}",
                target_dir.display()
            ))
        })?;

        fs::copy(&source_db, &target_db).map_err(|err| {
            AppError::Storage(format!(
                "Failed to migrate legacy database '{}' -> '{}': {err}",
                source_db.display(),
                target_db.display()
            ))
        })?;

        for suffix in ["-wal", "-shm"] {
            let sidecar_src = PathBuf::from(format!("{}{suffix}", source_db.display()));
            if sidecar_src.exists() {
                let sidecar_dst = PathBuf::from(format!("{}{suffix}", target_db.display()));
                fs::copy(&sidecar_src, &sidecar_dst).map_err(|err| {
                    AppError::Storage(format!(
                        "Failed to migrate legacy SQLite sidecar '{}' -> '{}': {err}",
                        sidecar_src.display(),
                        sidecar_dst.display()
                    ))
                })?;
            }
        }

        tracing::info!(
            code = "STO-015",
            from = %source_db.display(),
            to = %target_db.display(),
            "Migrated legacy Prism workspace database to noexp"
        );
        Ok(true)
    }

    /// Resolves the matching legacy directory for `target_data_dir` and runs one-time migration.
    pub fn migrate_default_legacy_data_if_needed(
        target_data_dir: impl AsRef<Path>,
    ) -> AppResult<bool> {
        let target_dir = target_data_dir.as_ref();
        let legacy_dir = if target_dir.file_name().and_then(|s| s.to_str())
            == Some(DEFAULT_APP_IDENTIFIER)
        {
            target_dir
                .parent()
                .map(|parent| parent.join(LEGACY_APP_IDENTIFIER))
                .unwrap_or_else(Self::legacy_data_dir)
        } else {
            Self::legacy_data_dir()
        };
        Self::migrate_legacy_data_if_needed(target_dir, legacy_dir)
    }
    /// Acquires an exclusive non-blocking lock on `<data_dir>/noexp.lock`.
    pub fn acquire_in_dir(data_dir: impl AsRef<Path>) -> AppResult<Self> {
        let dir = data_dir.as_ref();
        fs::create_dir_all(dir).map_err(|err| {
            AppError::Storage(format!(
                "Failed to prepare data directory '{}' for instance lock: {err}",
                dir.display()
            ))
        })?;

        let lock_path = dir.join(LOCK_FILE_NAME);
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|err| {
                AppError::Storage(format!(
                    "Failed to open instance lock '{}': {err}",
                    lock_path.display()
                ))
            })?;

        match file.try_lock() {
            Ok(()) => {
                // Record owning PID for diagnostics; lock ownership is enforced by the OS handle.
                if let Err(err) = file
                    .set_len(0)
                    .and_then(|()| file.seek(SeekFrom::Start(0)))
                    .and_then(|_| writeln!(file, "{}", std::process::id()))
                    .and_then(|()| file.flush())
                {
                    return Err(AppError::Storage(format!(
                        "Failed to write PID to instance lock '{}': {err}",
                        lock_path.display()
                    )));
                }
                Ok(Self {
                    _file: file,
                    path: lock_path,
                })
            }
            Err(TryLockError::WouldBlock) => Err(AppError::Storage(format!(
                "Another noexp instance is already running for data directory '{}' (lock: {})",
                dir.display(),
                lock_path.display()
            ))),
            Err(TryLockError::Error(err)) => Err(AppError::Storage(format!(
                "Failed to acquire instance lock '{}': {err}",
                lock_path.display()
            ))),
        }
    }

    /// Acquires an exclusive instance lock in the parent directory of `db_path`
    /// (so `desktop` and `server` pointing at the same SQLite database share one lock file).
    pub fn acquire_for_db(db_path: impl AsRef<Path>) -> AppResult<Self> {
        let parent = db_path
            .as_ref()
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        Self::acquire_in_dir(parent)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;

    #[test]
    fn instance_lock_blocks_second_holder_and_releases_on_drop() {
        let dir = tempdir().expect("tempdir");
        let db_path = dir.path().join(DEFAULT_DB_FILE_NAME);

        let first = InstanceLock::acquire_in_dir(dir.path()).expect("first lock should succeed");
        assert_eq!(first.path(), dir.path().join(LOCK_FILE_NAME));
        let pid_text = fs::read_to_string(first.path()).expect("read lock pid");
        assert_eq!(pid_text.trim(), std::process::id().to_string());

        // A second shell targeting the same DB / data dir must be rejected immediately.
        let conflict = InstanceLock::acquire_for_db(&db_path)
            .expect_err("second concurrent instance lock must fail");
        assert!(
            matches!(conflict, AppError::Storage(ref msg) if msg.contains("already running")),
            "unexpected error: {conflict:?}"
        );

        drop(first);

        // Once the first instance exits/drops the lock, acquisition succeeds again.
        let reacquired =
            InstanceLock::acquire_for_db(&db_path).expect("lock should succeed after drop");
        assert_eq!(reacquired.path(), dir.path().join(LOCK_FILE_NAME));
    }

    #[test]
    fn default_data_dir_and_db_path_align_with_desktop_app_data_dir() {
        let fallback = resolve_data_dir_for_identifier(DEFAULT_APP_IDENTIFIER, None, None, None);
        assert_eq!(fallback, PathBuf::from("."));

        let resolved = resolve_data_dir_for_identifier(
            DEFAULT_APP_IDENTIFIER,
            Some("/Users/tester"),
            Some("/xdg/data"),
            Some("C:\\Users\\tester\\AppData\\Roaming"),
        );
        assert_eq!(
            resolved.file_name().and_then(|s| s.to_str()),
            Some(DEFAULT_APP_IDENTIFIER)
        );
        assert_eq!(
            InstanceLock::default_db_path()
                .file_name()
                .and_then(|s| s.to_str()),
            Some(DEFAULT_DB_FILE_NAME)
        );
    }

    #[test]
    fn a12_migrates_legacy_prism_data_dir_once_and_preserves_conversations() {
        use std::sync::Arc;

        use crate::{MemorySecretStore, SqliteStore};

        let root = tempdir().expect("tempdir");
        let legacy_dir = root.path().join(LEGACY_APP_IDENTIFIER);
        let target_dir = root.path().join(DEFAULT_APP_IDENTIFIER);
        fs::create_dir_all(&legacy_dir).expect("create legacy dir");

        let legacy_db = legacy_dir.join(LEGACY_DB_FILE_NAME);
        {
            let store = SqliteStore::open_with_secret_backend(
                &legacy_db,
                Arc::new(MemorySecretStore::default()),
            )
            .expect("create legacy db");
            store
                .create_conversation(Some("Legacy Prism Chat".to_string()), None, None)
                .expect("create legacy conversation");
        }

        // First launch under noexp identifier migrates the legacy DB automatically.
        let migrated = InstanceLock::migrate_default_legacy_data_if_needed(&target_dir)
            .expect("migrate legacy data");
        assert!(migrated, "expected first migration to copy legacy database");

        let target_db = target_dir.join(DEFAULT_DB_FILE_NAME);
        assert!(target_db.exists(), "noexp_workspace.db must exist after migration");
        assert!(legacy_db.exists(), "legacy prism_workspace.db must remain intact as backup");

        let opened = SqliteStore::open_with_secret_backend(
            &target_db,
            Arc::new(MemorySecretStore::default()),
        )
        .expect("open migrated db");
        let convs = opened.list_conversations(None).expect("list conversations");
        assert_eq!(convs.len(), 1);
        assert_eq!(convs[0].title, "Legacy Prism Chat");

        // Second call is idempotent and does not overwrite existing noexp DB.
        opened
            .create_conversation(Some("New noexp Chat".to_string()), None, None)
            .expect("create new conversation");
        let migrated_again = InstanceLock::migrate_default_legacy_data_if_needed(&target_dir)
            .expect("second migration check");
        assert!(!migrated_again, "migration must be one-time and idempotent");
        assert_eq!(opened.list_conversations(None).expect("list").len(), 2);
    }
}

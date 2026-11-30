use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use kernel::{AppError, AppResult};

pub const LOCK_FILE_NAME: &str = "noexp.lock";
pub const DEFAULT_APP_IDENTIFIER: &str = "ai.prism.workspace";
pub const DEFAULT_DB_FILE_NAME: &str = "prism_workspace.db";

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
fn resolve_default_data_dir(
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
                .join(DEFAULT_APP_IDENTIFIER);
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(dir) = appdata.map(str::trim).filter(|s| !s.is_empty()) {
            return PathBuf::from(dir).join(DEFAULT_APP_IDENTIFIER);
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = xdg_data_home.map(str::trim).filter(|s| !s.is_empty()) {
            return PathBuf::from(xdg).join(DEFAULT_APP_IDENTIFIER);
        }
        if let Some(h) = home.map(str::trim).filter(|s| !s.is_empty()) {
            return PathBuf::from(h)
                .join(".local")
                .join("share")
                .join(DEFAULT_APP_IDENTIFIER);
        }
    }
    PathBuf::from(".")
}

impl InstanceLock {
    /// Returns the default OS application data directory aligned with Tauri's `app_data_dir()`
    /// (`ai.prism.workspace`) so zero-arg `desktop` and `server` shells share the same DB and lock.
    pub fn default_data_dir() -> PathBuf {
        let home = std::env::var("HOME").ok();
        let xdg = std::env::var("XDG_DATA_HOME").ok();
        let appdata = std::env::var("APPDATA").ok();
        resolve_default_data_dir(home.as_deref(), xdg.as_deref(), appdata.as_deref())
    }

    /// Returns the default SQLite database path inside `default_data_dir()`.
    pub fn default_db_path() -> PathBuf {
        Self::default_data_dir().join(DEFAULT_DB_FILE_NAME)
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
        let db_path = dir.path().join("prism_workspace.db");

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
        let fallback = resolve_default_data_dir(None, None, None);
        assert_eq!(fallback, PathBuf::from("."));

        let resolved = resolve_default_data_dir(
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
}

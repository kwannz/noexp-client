use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use kernel::{AppError, AppResult};

pub const LOCK_FILE_NAME: &str = "noexp.lock";

/// Process-exclusive non-blocking OS file lock ensuring only one shell (`desktop` or `server`)
/// operates on a given data directory at a time.
///
/// The OS automatically releases the lock when this guard is dropped or the process exits.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
    path: PathBuf,
}

impl InstanceLock {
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
}

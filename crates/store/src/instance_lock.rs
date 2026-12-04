//! 职责：提供跨进程非阻塞排他文件锁（`InstanceLock`）与平台应用数据目录解析，确保 `desktop` 与 `server` 不会双写同一数据库目录。
//! 边界与依赖：位于 `crates/store`，仅依赖标准库文件锁与 `kernel::APP_IDENTIFIER`。
//! 核心不变量/约束：锁生命周期与 OS 文件句柄绑定；正式构建与灰度构建通过 `APP_IDENTIFIER` 严格物理隔离。

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use kernel::{AppError, AppResult};

pub const LOCK_FILE_NAME: &str = "noexp.lock";
pub const DEFAULT_DB_FILE_NAME: &str = "noexp_workspace.db";

#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
    path: PathBuf,
}

#[allow(unused_variables)]
fn resolve_data_dir_for_identifier(
    identifier: &str,
    home: Option<&Path>,
    xdg_data_home: Option<&str>,
    appdata: Option<&str>,
) -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(h) = home {
        return h
            .join("Library")
            .join("Application Support")
            .join(identifier);
    }
    #[cfg(target_os = "windows")]
    if let Some(dir) = appdata.map(str::trim).filter(|s| !s.is_empty()) {
        return PathBuf::from(dir).join(identifier);
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = xdg_data_home.map(str::trim).filter(|s| !s.is_empty()) {
            return PathBuf::from(xdg).join(identifier);
        }
        if let Some(h) = home {
            return h.join(".local").join("share").join(identifier);
        }
    }
    PathBuf::from(".")
}

impl InstanceLock {
    pub fn default_data_dir() -> PathBuf {
        let (xdg, appdata) = (
            std::env::var("XDG_DATA_HOME").ok(),
            std::env::var("APPDATA").ok(),
        );
        resolve_data_dir_for_identifier(
            kernel::APP_IDENTIFIER,
            kernel::home_dir().as_deref(),
            xdg.as_deref(),
            appdata.as_deref(),
        )
    }

    pub fn default_db_path() -> PathBuf {
        Self::default_data_dir().join(DEFAULT_DB_FILE_NAME)
    }

    pub fn acquire_in_dir(data_dir: impl AsRef<Path>) -> AppResult<Self> {
        let dir = data_dir.as_ref();
        fs::create_dir_all(dir).map_err(|e| {
            AppError::Storage(format!(
                "Failed to prepare data directory '{}' for instance lock: {e}",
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
            .map_err(|e| {
                AppError::Storage(format!(
                    "Failed to open instance lock '{}': {e}",
                    lock_path.display()
                ))
            })?;
        match file.try_lock() {
            Ok(()) => {
                file.set_len(0)
                    .and_then(|()| file.seek(SeekFrom::Start(0)))
                    .and_then(|_| writeln!(file, "{}", std::process::id()))
                    .and_then(|()| file.flush())
                    .map_err(|e| {
                        AppError::Storage(format!(
                            "Failed to write PID to instance lock '{}': {e}",
                            lock_path.display()
                        ))
                    })?;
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
            Err(TryLockError::Error(e)) => Err(AppError::Storage(format!(
                "Failed to acquire instance lock '{}': {e}",
                lock_path.display()
            ))),
        }
    }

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
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn instance_lock_blocks_second_holder_and_releases_on_drop() {
        let dir = tempdir().expect("tempdir");
        let db_path = dir.path().join(DEFAULT_DB_FILE_NAME);
        let first = InstanceLock::acquire_in_dir(dir.path()).expect("first lock");
        assert_eq!(first.path(), dir.path().join(LOCK_FILE_NAME));
        assert_eq!(
            fs::read_to_string(first.path()).expect("pid").trim(),
            std::process::id().to_string()
        );
        let conflict = InstanceLock::acquire_for_db(&db_path).expect_err("second must fail");
        assert!(matches!(conflict, AppError::Storage(ref m) if m.contains("already running")));
        drop(first);
        let reacquired = InstanceLock::acquire_for_db(&db_path).expect("reacquire");
        assert_eq!(reacquired.path(), dir.path().join(LOCK_FILE_NAME));
    }

    #[test]
    fn default_data_dir_and_db_path_align_with_desktop_app_data_dir() {
        assert_eq!(
            resolve_data_dir_for_identifier(kernel::APP_IDENTIFIER, None, None, None),
            PathBuf::from(".")
        );
        let resolved = resolve_data_dir_for_identifier(
            kernel::APP_IDENTIFIER,
            Some(Path::new("/Users/tester")),
            Some("/xdg/data"),
            Some("C:\\Users\\tester\\AppData\\Roaming"),
        );
        assert_eq!(
            resolved.file_name().and_then(|s| s.to_str()),
            Some(kernel::APP_IDENTIFIER)
        );
        assert_eq!(
            InstanceLock::default_db_path()
                .file_name()
                .and_then(|s| s.to_str()),
            Some(DEFAULT_DB_FILE_NAME)
        );
    }
}

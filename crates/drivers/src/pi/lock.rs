//! 职责：提供会话级 JSONL 文件排他锁（`SessionFileLock`），阻止同一会话文件被并发写入（如并发回合、`/fork` 或导出器竞争）。
//! 边界与依赖：位于 `crates/drivers/src/pi`，仅依赖 `std::fs::File::try_lock`、`tokio::sync::Notify` 与 `crate::terminal::sandbox::canonicalize_best_effort`。
//! 核心不变量/约束：同时结合进程内 canonical 路径集与内核 `File::try_lock()` 双重互斥；解锁时绝不 `unlink` 锁文件，杜绝 Unix `flock` inode 替换竞态。

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use kernel::AppResult;

use super::error::PiError;
use crate::terminal::sandbox::canonicalize_best_effort;

const CROSS_PROCESS_POLL_INTERVAL: Duration = Duration::from_millis(25);

#[derive(Default)]
struct InProcessLockTable {
    held: HashSet<PathBuf>,
    waiters: HashMap<PathBuf, Arc<Notify>>,
}

static IN_PROCESS_LOCKS: OnceLock<Mutex<InProcessLockTable>> = OnceLock::new();

fn lock_table() -> &'static Mutex<InProcessLockTable> {
    IN_PROCESS_LOCKS.get_or_init(|| Mutex::new(InProcessLockTable::default()))
}

fn lock_file_path_for(session_jsonl: &Path) -> PathBuf {
    let canon = canonicalize_best_effort(session_jsonl);
    let mut os = canon.into_os_string();
    os.push(".advisory.lock");
    PathBuf::from(os)
}

fn open_lock_file(lock_path: &Path, session_jsonl: &Path) -> Result<File, PiError> {
    if let Some(parent) = lock_path.parent() {
        fs::create_dir_all(parent).map_err(|err| PiError::SessionLocked {
            path: session_jsonl.to_path_buf(),
            detail: format!(
                "failed to create session lock parent '{}': {err}",
                parent.display()
            ),
        })?;
    }
    let mut opts = OpenOptions::new();
    opts.create(true).read(true).write(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(lock_path).map_err(|err| PiError::SessionLocked {
        path: session_jsonl.to_path_buf(),
        detail: format!("failed to open lock file '{}': {err}", lock_path.display()),
    })
}

/// RAII exclusive advisory lock guarding a single `pi` JSONL v3 session file (`PI-007`).
pub struct SessionFileLock {
    session_path: PathBuf,
    lock_path: PathBuf,
    file: File,
}

impl SessionFileLock {
    /// Attempts to acquire the session lock immediately without blocking; returns `PI-007` if held.
    pub fn try_acquire(session_jsonl: &Path) -> AppResult<Self> {
        let session_canon = canonicalize_best_effort(session_jsonl);
        let lock_path = lock_file_path_for(&session_canon);
        let file = open_lock_file(&lock_path, &session_canon)?;

        {
            let mut guard = match lock_table().lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            if !guard.held.insert(lock_path.clone()) {
                return Err(PiError::SessionLocked {
                    path: session_canon,
                    detail: "session is already locked by an active turn in this process"
                        .to_string(),
                }
                .into());
            }
        }

        match file.try_lock() {
            Ok(()) => Ok(Self {
                session_path: session_canon,
                lock_path,
                file,
            }),
            Err(std::fs::TryLockError::WouldBlock) => {
                release_in_process_entry(&lock_path);
                Err(PiError::SessionLocked {
                    path: session_canon,
                    detail: "session file is locked by another process".to_string(),
                }
                .into())
            }
            Err(std::fs::TryLockError::Error(err)) => {
                release_in_process_entry(&lock_path);
                Err(PiError::SessionLocked {
                    path: session_canon,
                    detail: format!("OS file lock failed: {err}"),
                }
                .into())
            }
        }
    }

    /// Acquires the session lock asynchronously within `timeout`, waking immediately on in-process unlock.
    pub async fn acquire(session_jsonl: &Path, timeout: Duration) -> AppResult<Self> {
        let deadline = Instant::now() + timeout;
        let session_canon = canonicalize_best_effort(session_jsonl);
        let lock_path = lock_file_path_for(&session_canon);

        loop {
            let notify = {
                let mut guard = match lock_table().lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                Arc::clone(
                    guard
                        .waiters
                        .entry(lock_path.clone())
                        .or_insert_with(|| Arc::new(Notify::new())),
                )
            };
            let notified = notify.notified();
            tokio::pin!(notified);
            // Register waiter interest BEFORE `try_acquire` so no unlock notification can be missed.
            notified.as_mut().enable();

            match Self::try_acquire(&session_canon) {
                Ok(lock) => return Ok(lock),
                Err(err) => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(err);
                    }
                    let remaining = deadline.saturating_duration_since(now);
                    let step = remaining.min(CROSS_PROCESS_POLL_INTERVAL);
                    if tokio::time::timeout(step, &mut notified).await.is_err() {
                        // Cross-process holder or timer tick; retry until deadline.
                    }
                }
            }
        }
    }

    // integration-test-hook: crates/drivers/tests/pi_pool_and_lock_tests.rs inspects locked session path.
    pub fn session_path(&self) -> &Path {
        &self.session_path
    }
}

fn release_in_process_entry(lock_path: &Path) {
    let maybe_notify = {
        let mut guard = match lock_table().lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.held.remove(lock_path);
        guard.waiters.get(lock_path).cloned()
    };
    if let Some(notify) = maybe_notify {
        notify.notify_waiters();
    }
}

impl Drop for SessionFileLock {
    fn drop(&mut self) {
        if let Err(err) = self.file.unlock() {
            tracing::warn!(
                module = "PI",
                path = %self.lock_path.display(),
                error = %err,
                "Failed to unlock pi session advisory lock file"
            );
        }
        release_in_process_entry(&self.lock_path);
    }
}

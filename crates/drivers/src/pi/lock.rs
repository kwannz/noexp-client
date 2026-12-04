//! 职责：提供会话级 JSONL 文件排他锁（`SessionFileLock`），阻止同一会话文件被并发写入（如并发回合、`/fork` 或导出器竞争）。
//! 边界与依赖：位于 `crates/drivers/src/pi`，仅依赖 `std::fs::File::try_lock`、`tokio::sync::Notify` 与 `crate::terminal::sandbox::canonicalize_best_effort`。
//! 核心不变量/约束：同时结合进程内 canonical 路径集与内核 `File::try_lock()` 双重互斥；解锁时绝不 `unlink` 锁文件，杜绝 Unix `flock` inode 替换竞态。

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use kernel::{AppError, AppResult};

use super::error::PiError;
use crate::terminal::sandbox::canonicalize_best_effort;

const CROSS_PROCESS_POLL_INTERVAL: Duration = Duration::from_millis(25);

struct WaiterSlot {
    notify: Arc<Notify>,
    count: usize,
}

#[derive(Default)]
struct InProcessLockTable {
    held: HashSet<PathBuf>,
    waiters: HashMap<PathBuf, WaiterSlot>,
}

static IN_PROCESS_LOCKS: OnceLock<Mutex<InProcessLockTable>> = OnceLock::new();

fn lock_table() -> &'static Mutex<InProcessLockTable> {
    IN_PROCESS_LOCKS.get_or_init(|| Mutex::new(InProcessLockTable::default()))
}

fn lock_guard() -> std::sync::MutexGuard<'static, InProcessLockTable> {
    lock_table()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

struct LockWaiterGuard {
    lock_path: PathBuf,
}

impl LockWaiterGuard {
    fn register(lock_path: PathBuf) -> (Arc<Notify>, Self) {
        let mut guard = lock_guard();
        let entry = guard
            .waiters
            .entry(lock_path.clone())
            .or_insert_with(|| WaiterSlot {
                notify: Arc::new(Notify::new()),
                count: 0,
            });
        entry.count += 1;
        (Arc::clone(&entry.notify), Self { lock_path })
    }
}

impl Drop for LockWaiterGuard {
    fn drop(&mut self) {
        let mut guard = lock_guard();
        let remove = match guard.waiters.get_mut(&self.lock_path) {
            Some(entry) => {
                entry.count = entry.count.saturating_sub(1);
                entry.count == 0
            }
            None => false,
        };
        if remove {
            guard.waiters.remove(&self.lock_path);
        }
    }
}

enum LockAttemptError {
    Contended(PiError),
    Permanent(AppError),
}

impl LockAttemptError {
    fn into_app_error(self) -> AppError {
        match self {
            Self::Contended(err) => err.into(),
            Self::Permanent(err) => err,
        }
    }
}

fn classify_lock_io_error(
    err: std::io::Error,
    session_jsonl: &Path,
    action: &str,
) -> LockAttemptError {
    let detail = format!("{action} '{}': {err}", session_jsonl.display());
    match err.kind() {
        ErrorKind::WouldBlock | ErrorKind::Interrupted => {
            LockAttemptError::Contended(PiError::SessionLocked {
                path: session_jsonl.to_path_buf(),
                detail,
            })
        }
        ErrorKind::PermissionDenied
        | ErrorKind::NotFound
        | ErrorKind::NotADirectory
        | ErrorKind::IsADirectory
        | ErrorKind::ReadOnlyFilesystem
        | ErrorKind::InvalidInput => {
            LockAttemptError::Permanent(PiError::SandboxUnavailable { detail }.into())
        }
        _ => LockAttemptError::Permanent(PiError::Transport { detail }.into()),
    }
}

fn lock_file_path_for(session_jsonl: &Path) -> PathBuf {
    let canon = canonicalize_best_effort(session_jsonl);
    let mut os = canon.into_os_string();
    os.push(".advisory.lock");
    PathBuf::from(os)
}

fn open_lock_file(lock_path: &Path, session_jsonl: &Path) -> Result<File, LockAttemptError> {
    if let Some(parent) = lock_path.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            classify_lock_io_error(
                err,
                session_jsonl,
                "failed to create session lock parent for",
            )
        })?;
    }
    let mut opts = OpenOptions::new();
    opts.create(true).read(true).write(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(lock_path).map_err(|err| {
        classify_lock_io_error(err, session_jsonl, "failed to open session lock file for")
    })
}

/// RAII exclusive advisory lock guarding a single `pi` JSONL v3 session file (`PI-007`).
pub struct SessionFileLock {
    session_path: PathBuf,
    lock_path: PathBuf,
    file: File,
}

impl SessionFileLock {
    fn try_acquire_classified(session_canon: &Path) -> Result<Self, LockAttemptError> {
        let lock_path = lock_file_path_for(session_canon);
        let file = open_lock_file(&lock_path, session_canon)?;
        {
            let mut guard = lock_guard();
            if !guard.held.insert(lock_path.clone()) {
                return Err(LockAttemptError::Contended(PiError::SessionLocked {
                    path: session_canon.to_path_buf(),
                    detail: "session is already locked by an active turn in this process"
                        .to_string(),
                }));
            }
        }

        match file.try_lock() {
            Ok(()) => Ok(Self {
                session_path: session_canon.to_path_buf(),
                lock_path,
                file,
            }),
            Err(std::fs::TryLockError::WouldBlock) => {
                release_in_process_entry(&lock_path);
                Err(LockAttemptError::Contended(PiError::SessionLocked {
                    path: session_canon.to_path_buf(),
                    detail: "session file is locked by another process".to_string(),
                }))
            }
            Err(std::fs::TryLockError::Error(err)) => {
                release_in_process_entry(&lock_path);
                Err(classify_lock_io_error(
                    err,
                    session_canon,
                    "OS file lock failed for",
                ))
            }
        }
    }

    /// Attempts to acquire the session lock immediately without blocking; returns `PI-007` if held.
    pub fn try_acquire(session_jsonl: &Path) -> AppResult<Self> {
        let session_canon = canonicalize_best_effort(session_jsonl);
        Self::try_acquire_classified(&session_canon).map_err(LockAttemptError::into_app_error)
    }

    /// Acquires the session lock asynchronously within `timeout`, waking immediately on in-process unlock.
    pub async fn acquire(session_jsonl: &Path, timeout: Duration) -> AppResult<Self> {
        let deadline = Instant::now() + timeout;
        let session_canon = canonicalize_best_effort(session_jsonl);
        let lock_path = lock_file_path_for(&session_canon);

        loop {
            let (notify, _waiter_guard) = LockWaiterGuard::register(lock_path.clone());
            let notified = notify.notified();
            tokio::pin!(notified);
            // Register waiter interest BEFORE `try_acquire` so no unlock notification can be missed.
            notified.as_mut().enable();

            match Self::try_acquire_classified(&session_canon) {
                Ok(lock) => return Ok(lock),
                Err(LockAttemptError::Permanent(err)) => return Err(err),
                Err(LockAttemptError::Contended(err)) => {
                    let now = Instant::now();
                    if now >= deadline {
                        return Err(err.into());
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
        let mut guard = lock_guard();
        guard.held.remove(lock_path);
        guard.waiters.get(lock_path).map(|w| Arc::clone(&w.notify))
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

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;

    #[tokio::test]
    async fn permanent_io_error_fails_fast_and_waiter_entries_reclaim_to_zero() {
        let dir = tempdir().expect("tempdir");
        let blocker = dir.path().join("blocker_file");
        fs::write(&blocker, b"not-a-dir").unwrap();
        let impossible_session = blocker.join("nested").join("session.jsonl");

        let started = Instant::now();
        let err = match SessionFileLock::acquire(&impossible_session, Duration::from_secs(3)).await
        {
            Ok(_) => panic!("impossible parent path must fail"),
            Err(err) => err,
        };
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "permanent I/O error spun for {:?} instead of failing immediately",
            started.elapsed()
        );
        assert_ne!(
            err.code(),
            "PI-007",
            "permanent I/O error must not masquerade as transient SessionLocked: {err}"
        );

        // Property check: across 120 distinct session paths with contended + cancelled acquires,
        // `IN_PROCESS_LOCKS` reclaims both `held` and `waiters` back to empty once guards drop.
        let base_dir = dir.path().join("reclaim");
        for i in 0..120_u32 {
            let p = base_dir.join(format!("c-{i}")).join("session.jsonl");
            let held = SessionFileLock::try_acquire(&p).expect("hold");
            let waiter = SessionFileLock::acquire(&p, Duration::from_millis(200));
            let _ = tokio::time::timeout(Duration::from_millis(2), waiter).await;
            drop(held);
            let reacquired = SessionFileLock::acquire(&p, Duration::from_secs(1))
                .await
                .expect("reacquire");
            drop(reacquired);
        }
        let guard = lock_table().lock().expect("lock table");
        assert!(
            guard.waiters.keys().all(|k| !k.starts_with(&base_dir)),
            "IN_PROCESS_LOCKS leaked idle waiter entries: {:?}",
            guard.waiters.keys().collect::<Vec<_>>()
        );
        assert!(guard.held.iter().all(|k| !k.starts_with(&base_dir)));
    }
}

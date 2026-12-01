//! Same-turn concurrent tool execution primitives (Section 6.3):
//! - `AdaptiveConcurrency`: default concurrency cap = 3, automatically decrements by 1 down to 1
//!   on HTTP 429 / rate-limit responses.
//! - `KeyedResourceLocks`: serializes concurrent calls targeting the same BrowserSpace or same
//!   SSH host while allowing independent targets to run in parallel.
//! - `extract_resource_lock_key`: derives the resource serialization key for a tool call.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use serde_json::Value;
use tokio::sync::{oneshot, Mutex as AsyncMutex, OwnedMutexGuard, Semaphore};

use kernel::ToolCallRequest;

pub const DEFAULT_TOOL_CONCURRENCY: usize = 3;
pub const MIN_TOOL_CONCURRENCY: usize = 1;

/// Adaptive concurrency controller shared across a run (Section 6.3).
/// Starts at `initial_cap` (default 3) and decrements by 1 down to 1 whenever rate-limited (429).
#[derive(Debug)]
pub struct AdaptiveConcurrency {
    current_cap: AtomicUsize,
}

impl Default for AdaptiveConcurrency {
    fn default() -> Self {
        Self::new(DEFAULT_TOOL_CONCURRENCY)
    }
}

impl AdaptiveConcurrency {
    pub fn new(initial_cap: usize) -> Self {
        Self {
            current_cap: AtomicUsize::new(initial_cap.max(MIN_TOOL_CONCURRENCY)),
        }
    }

    pub fn current_cap(&self) -> usize {
        self.current_cap.load(Ordering::SeqCst)
    }

    /// Decrements concurrency cap by 1 down to `MIN_TOOL_CONCURRENCY` (1) on HTTP 429 / rate limit.
    /// Returns `(previous_cap, new_cap)`.
    pub fn on_rate_limit(&self) -> (usize, usize) {
        let mut prev = self.current_cap.load(Ordering::SeqCst);
        loop {
            let next = prev.saturating_sub(1).max(MIN_TOOL_CONCURRENCY);
            if next == prev {
                return (prev, next);
            }
            match self.current_cap.compare_exchange(
                prev,
                next,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return (prev, next),
                Err(actual) => prev = actual,
            }
        }
    }
}

/// Keyed async mutex table ensuring concurrent tool calls touching the same resource
/// (same `BrowserSpace` or same `SshHost`) execute strictly sequentially while calls to
/// distinct resources execute concurrently.
#[derive(Debug, Default)]
pub struct KeyedResourceLocks {
    locks: StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>,
}

impl KeyedResourceLocks {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn lock_key(&self, key: &str) -> OwnedMutexGuard<()> {
        let mutex = {
            let mut guard = self
                .locks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            Arc::clone(
                guard
                    .entry(key.to_string())
                    .or_insert_with(|| Arc::new(AsyncMutex::new(()))),
            )
        };
        mutex.lock_owned().await
    }
}

/// Derives the resource lock key for a tool call so concurrent calls against the same
/// BrowserSpace or same SSH host queue strictly in order (Section 6.3).
pub fn extract_resource_lock_key(tc: &ToolCallRequest, conversation_id: &str) -> Option<String> {
    let parsed: Option<Value> = serde_json::from_str(&tc.arguments).ok();
    match tc.name.as_str() {
        "ego_browser_run" => {
            let space_id = parsed
                .as_ref()
                .and_then(|v| v.get("space_id").or_else(|| v.get("spaceId")))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            match space_id {
                Some(sid) => Some(format!("browser:space:{sid}")),
                None => Some(format!("browser:conv:{conversation_id}")),
            }
        }
        "ssh_exec" => {
            let profile_id = parsed
                .as_ref()
                .and_then(|v| v.get("profile_id").or_else(|| v.get("profileId")))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("default");
            Some(format!("ssh:host:{profile_id}"))
        }
        "remember" => Some(format!("memory:write:{conversation_id}")),
        "workspace_read_file" | "workspace_write_file" | "workspace_terminal_exec" => {
            Some(format!("workspace:conv:{conversation_id}"))
        }
        _ => None,
    }
}

/// Runs a batch of indexed tasks concurrently up to `cap`, serializing tasks that share
/// a non-`None` `resource_key` via `locks`, and ALWAYS returning outputs in exact original
/// input index order `0..items.len()` regardless of completion order.
pub async fn run_indexed_batch<T, R, F, Fut>(
    items: Vec<(Option<String>, T)>,
    cap: usize,
    locks: Arc<KeyedResourceLocks>,
    worker: F,
) -> Vec<R>
where
    T: Send + 'static,
    R: Send + 'static,
    F: Fn(usize, T) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
{
    let total = items.len();
    if total == 0 {
        return Vec::new();
    }
    let effective_cap = cap.max(MIN_TOOL_CONCURRENCY);
    if effective_cap == 1 || total == 1 {
        let mut results = Vec::with_capacity(total);
        for (idx, (key, item)) in items.into_iter().enumerate() {
            let _guard = match key {
                Some(k) => Some(locks.lock_key(&k).await),
                None => None,
            };
            results.push(worker(idx, item).await);
        }
        return results;
    }

    let sem = Arc::new(Semaphore::new(effective_cap));
    let worker = Arc::new(worker);
    let mut handles = Vec::with_capacity(total);
    let mut key_tails: HashMap<String, oneshot::Receiver<()>> = HashMap::new();

    for (idx, (key, item)) in items.into_iter().enumerate() {
        let sem_c = Arc::clone(&sem);
        let locks_c = Arc::clone(&locks);
        let worker_c = Arc::clone(&worker);
        let prev_rx = key.as_ref().and_then(|k| key_tails.remove(k));
        let next_tx = if let Some(ref k) = key {
            let (tx, rx) = oneshot::channel();
            key_tails.insert(k.clone(), rx);
            Some(tx)
        } else {
            None
        };
        handles.push(tokio::spawn(async move {
            // Preserve strict FIFO ordering among same-key items in the same batch (e.g.
            // `[workspace_read_file, workspace_write_file]`) even on multi-threaded runtimes.
            if let Some(rx) = prev_rx {
                let _prev_done = rx.await;
            }
            // Acquire keyed resource lock BEFORE semaphore slot so blocked same-resource
            // items never starve unrelated concurrent items of semaphore permits.
            let _resource_guard = match key {
                Some(k) => Some(locks_c.lock_key(&k).await),
                None => None,
            };
            let _permit = sem_c
                .acquire_owned()
                .await
                .expect("batch semaphore never closed");
            let out = worker_c(idx, item).await;
            if let Some(tx) = next_tx {
                let _notified = tx.send(());
            }
            (idx, out)
        }));
    }

    let mut ordered: Vec<Option<R>> = (0..total).map(|_| None).collect();
    for handle in handles {
        let (idx, res) = handle.await.expect("batch worker task panicked");
        ordered[idx] = Some(res);
    }
    ordered
        .into_iter()
        .map(|slot| slot.expect("every batch index populated"))
        .collect()
}

/// Checks whether a gateway error message indicates HTTP 429 / rate limiting so the
/// concurrency controller can automatically throttle down by 1.
pub fn is_rate_limit_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("http 429")
        || lower.contains("429 ")
        || lower.contains("too many requests")
        || lower.contains("rate limit")
        || lower.contains("rate_limit")
}

//! Same-turn concurrent tool execution primitives (Section 6.3 / Card 1 Item 4):
//! - `AdaptiveConcurrency`: default concurrency cap = 3, automatically decrements by 1 down to 1
//!   on HTTP 429 / rate-limit responses and increments by 1 after every 5 consecutive successes
//!   back up to the default cap, tracked independently per gateway URL.
//! - `KeyedResourceLocks`: serializes concurrent calls targeting the same BrowserSpace or same
//!   SSH host while allowing independent targets to run in parallel.
//! - `extract_resource_lock_key`: derives the resource serialization key for a tool call.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex as StdMutex};

use serde_json::Value;
use tokio::sync::{oneshot, Mutex as AsyncMutex, OwnedMutexGuard, Semaphore};

use kernel::ToolCallRequest;

pub const DEFAULT_TOOL_CONCURRENCY: usize = 3;
pub const MIN_TOOL_CONCURRENCY: usize = 1;
pub const CONCURRENCY_RECOVERY_SUCCESS_STREAK: usize = 5;
const DEFAULT_GATEWAY_KEY: &str = "__default__";

#[derive(Debug, Clone, Copy)]
struct GatewayConcurrencyState {
    current_cap: usize,
    consecutive_successes: usize,
}

fn normalize_gateway_key(gateway_url: &str) -> String {
    let trimmed = gateway_url.trim().trim_end_matches('/').to_ascii_lowercase();
    if trimmed.is_empty() {
        DEFAULT_GATEWAY_KEY.to_string()
    } else {
        trimmed
    }
}

/// Adaptive concurrency controller shared across runs (Section 6.3 / M4).
/// Starts at `default_cap` (default 3), decrements by 1 down to 1 on rate-limit (429),
/// and recovers by +1 after every 5 consecutive successes up to `default_cap`, tracked
/// independently per gateway address.
#[derive(Debug)]
pub struct AdaptiveConcurrency {
    default_cap: usize,
    per_gateway: StdMutex<HashMap<String, GatewayConcurrencyState>>,
    last_gateway_key: StdMutex<String>,
}

impl Default for AdaptiveConcurrency {
    fn default() -> Self {
        Self::new(DEFAULT_TOOL_CONCURRENCY)
    }
}

impl AdaptiveConcurrency {
    pub fn new(initial_cap: usize) -> Self {
        Self {
            default_cap: initial_cap.max(MIN_TOOL_CONCURRENCY),
            per_gateway: StdMutex::new(HashMap::new()),
            last_gateway_key: StdMutex::new(DEFAULT_GATEWAY_KEY.to_string()),
        }
    }

    fn lock_map(&self) -> std::sync::MutexGuard<'_, HashMap<String, GatewayConcurrencyState>> {
        match self.per_gateway.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn active_key(&self) -> String {
        match self.last_gateway_key.lock() {
            Ok(g) => g.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn set_active_key(&self, key: &str) {
        let mut guard = match self.last_gateway_key.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if *guard != key {
            *guard = key.to_string();
        }
    }

    pub fn current_cap(&self) -> usize {
        let key = self.active_key();
        self.current_cap_for_gateway(&key)
    }

    pub fn current_cap_for_gateway(&self, gateway_url: &str) -> usize {
        let key = normalize_gateway_key(gateway_url);
        let map = self.lock_map();
        match map.get(&key) {
            Some(state) => state.current_cap,
            None => self.default_cap,
        }
    }

    /// Decrements concurrency cap by 1 down to `MIN_TOOL_CONCURRENCY` (1) on HTTP 429 / rate limit.
    /// Returns `(previous_cap, new_cap)`.
    #[cfg(test)]
    pub(crate) fn on_rate_limit(&self) -> (usize, usize) {
        let key = self.active_key();
        self.on_rate_limit_for_gateway(&key)
    }

    /// Per-gateway rate-limit throttle: resets consecutive success streak to 0 and decrements cap
    /// by 1 down to `MIN_TOOL_CONCURRENCY` (1).
    pub fn on_rate_limit_for_gateway(&self, gateway_url: &str) -> (usize, usize) {
        let key = normalize_gateway_key(gateway_url);
        self.set_active_key(&key);
        let mut map = self.lock_map();
        let entry = map.entry(key).or_insert(GatewayConcurrencyState {
            current_cap: self.default_cap,
            consecutive_successes: 0,
        });
        let prev = entry.current_cap;
        entry.consecutive_successes = 0;
        let next = prev.saturating_sub(1).max(MIN_TOOL_CONCURRENCY);
        entry.current_cap = next;
        (prev, next)
    }

    /// Per-gateway success feedback: after every `CONCURRENCY_RECOVERY_SUCCESS_STREAK` (5)
    /// consecutive successes while throttled, increments cap by 1 up to `default_cap`.
    /// Returns `(previous_cap, new_cap)`.
    pub fn on_success_for_gateway(&self, gateway_url: &str) -> (usize, usize) {
        let key = normalize_gateway_key(gateway_url);
        self.set_active_key(&key);
        let mut map = self.lock_map();
        let entry = map.entry(key).or_insert(GatewayConcurrencyState {
            current_cap: self.default_cap,
            consecutive_successes: 0,
        });
        let prev = entry.current_cap;
        if prev >= self.default_cap {
            entry.consecutive_successes = 0;
            return (prev, prev);
        }
        entry.consecutive_successes = entry.consecutive_successes.saturating_add(1);
        if entry.consecutive_successes >= CONCURRENCY_RECOVERY_SUCCESS_STREAK {
            entry.consecutive_successes = 0;
            let next = prev.saturating_add(1).min(self.default_cap);
            entry.current_cap = next;
            return (prev, next);
        }
        (prev, prev)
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
        "workspace_glob" | "workspace_grep" => None,
        "submit_plan" | "update_plan_step" => Some(format!("plan:conv:{conversation_id}")),
        "workspace_read_file"
        | "workspace_edit_file"
        | "workspace_write_file"
        | "workspace_terminal_exec" => Some(format!("workspace:conv:{conversation_id}")),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn per_gateway_concurrency_tracks_independently_and_resets_streak_on_429() {
        let ctrl = AdaptiveConcurrency::default();
        let gw_a = "https://gateway-a.example/v1";
        let gw_b = "https://gateway-b.example/v1";

        assert_eq!(ctrl.on_rate_limit_for_gateway(gw_a), (3, 2));
        assert_eq!(ctrl.on_rate_limit_for_gateway(gw_a), (2, 1));
        assert_eq!(ctrl.current_cap_for_gateway(gw_a), 1);
        assert_eq!(ctrl.current_cap_for_gateway(gw_b), 3);

        // 4 successes on gw_a followed by a 429 resets streak to 0.
        for _ in 0..4 {
            assert_eq!(ctrl.on_success_for_gateway(gw_a), (1, 1));
        }
        assert_eq!(ctrl.on_rate_limit_for_gateway(gw_a), (1, 1));
        assert_eq!(ctrl.on_success_for_gateway(gw_a), (1, 1));

        // 4 more successes (total 5 consecutive after reset) recover 1 -> 2.
        for _ in 0..3 {
            assert_eq!(ctrl.on_success_for_gateway(gw_a), (1, 1));
        }
        assert_eq!(ctrl.on_success_for_gateway(gw_a), (1, 2));
        assert_eq!(ctrl.current_cap_for_gateway(gw_b), 3);
    }
}

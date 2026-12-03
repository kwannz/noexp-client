//! Same-turn concurrent tool execution primitives (Section 6.3 / Card 1 Item 4):
//! - `AdaptiveConcurrency`: default concurrency cap = 3, automatically decrements by 1 down to 1
//!   on HTTP 429 / rate-limit responses and increments by 1 after every 5 consecutive successes
//!   back up to the default cap, tracked independently per gateway URL.
//! - `KeyedResourceLocks`: serializes concurrent calls targeting the same BrowserSpace or same
//!   SSH host while allowing independent targets to run in parallel.
//! - `extract_resource_lock_key_scoped`: derives the resource serialization key for a tool call.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex as StdMutex};

use serde_json::Value;
use tokio::sync::{oneshot, watch, Mutex as AsyncMutex, OwnedMutexGuard, Semaphore};

use kernel::ToolCallRequest;

use crate::guard::ask_gate::{scope_ask_lock_lease, HeldLockCounter, TaskResourceLockLease};
use crate::tools::registry::{self, ContextTool, ToolExecutor, WorkspaceOp};

pub const DEFAULT_TOOL_CONCURRENCY: usize = 3;
pub const DEFAULT_SUB_RUN_CONCURRENCY: usize = 3;
pub const MIN_TOOL_CONCURRENCY: usize = 1;
pub const CONCURRENCY_RECOVERY_SUCCESS_STREAK: usize = 5;
const DEFAULT_GATEWAY_KEY: &str = "__default__";

#[derive(Debug, Clone, Copy)]
struct GatewayConcurrencyState {
    current_cap: usize,
    consecutive_successes: usize,
}

fn normalize_gateway_key(gateway_url: &str) -> String {
    let trimmed = gateway_url
        .trim()
        .trim_end_matches('/')
        .to_ascii_lowercase();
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

/// RAII resource lock guard that releases both the underlying async mutex and the per-run
/// held-lock counter immediately when dropped (M14 / Card 4.2 & 4.4).
pub struct TrackedResourceLockGuard {
    _mutex_guard: KeyedLockGuard,
    held_by_run: Arc<StdMutex<HashMap<String, Vec<String>>>>,
    run_id: String,
    key: String,
}

impl TrackedResourceLockGuard {
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl Drop for TrackedResourceLockGuard {
    fn drop(&mut self) {
        let mut map = match self.held_by_run.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(list) = map.get_mut(&self.run_id) {
            if let Some(pos) = list.iter().position(|k| k == &self.key) {
                list.remove(pos);
            }
            if list.is_empty() {
                map.remove(&self.run_id);
            }
        }
    }
}

/// Keyed async mutex table ensuring concurrent tool calls touching the same resource
/// (same browser page, same worktree, same memory palace, or same SSH host) execute
/// sequentially while distinct resources execute in parallel, with per-run held-lock tracking.
#[derive(Debug, Default)]
pub struct KeyedResourceLocks {
    locks: LockTable,
    held_by_run: Arc<StdMutex<HashMap<String, Vec<String>>>>,
}

type LockTable = Arc<StdMutex<HashMap<String, Arc<AsyncMutex<()>>>>>;

fn lock_table(
    table: &LockTable,
) -> std::sync::MutexGuard<'_, HashMap<String, Arc<AsyncMutex<()>>>> {
    match table.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// One holder's or waiter's reference to a key's mutex. When the last one goes (held, waiting,
/// or a wait cancelled), the key leaves the table so it does not grow with every key ever used.
struct KeyRef {
    table: LockTable,
    key: String,
    mutex: Arc<AsyncMutex<()>>,
}

impl Drop for KeyRef {
    fn drop(&mut self) {
        let mut table = lock_table(&self.table);
        // Clones are only made under the table lock, so 2 (table + this) means nobody else.
        if Arc::strong_count(&self.mutex) == 2
            && table
                .get(&self.key)
                .is_some_and(|entry| Arc::ptr_eq(entry, &self.mutex))
        {
            table.remove(&self.key);
        }
    }
}

/// Holds one key of `KeyedResourceLocks`; releases the key on drop and forgets it when unused.
pub struct KeyedLockGuard {
    // Field order matters: the mutex guard (and its reference) drops before `_key` counts holders.
    _guard: OwnedMutexGuard<()>,
    _key: KeyRef,
}

impl KeyedResourceLocks {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn lock_key(&self, key: &str) -> KeyedLockGuard {
        let key_ref = {
            let mut table = lock_table(&self.locks);
            let mutex = Arc::clone(
                table
                    .entry(key.to_string())
                    .or_insert_with(|| Arc::new(AsyncMutex::new(()))),
            );
            KeyRef {
                table: Arc::clone(&self.locks),
                key: key.to_string(),
                mutex,
            }
        };
        let guard = Arc::clone(&key_ref.mutex).lock_owned().await;
        KeyedLockGuard {
            _guard: guard,
            _key: key_ref,
        }
    }

    /// Acquires the resource lock for `key` attributed to `run_id`, returning an RAII guard
    /// that decrements `held_locks_count(run_id)` on drop.
    pub async fn lock_key_for_run(&self, run_id: &str, key: &str) -> TrackedResourceLockGuard {
        let mutex_guard = self.lock_key(key).await;
        {
            let mut map = match self.held_by_run.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            map.entry(run_id.to_string())
                .or_default()
                .push(key.to_string());
        }
        TrackedResourceLockGuard {
            _mutex_guard: mutex_guard,
            held_by_run: Arc::clone(&self.held_by_run),
            run_id: run_id.to_string(),
            key: key.to_string(),
        }
    }

    /// Returns the number of resource locks currently held by `run_id`.
    pub fn held_locks_count(&self, run_id: &str) -> usize {
        let map = match self.held_by_run.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        match map.get(run_id) {
            Some(list) => list.len(),
            None => 0,
        }
    }
}

impl HeldLockCounter for KeyedResourceLocks {
    fn held_locks_count(&self, run_id: &str) -> usize {
        KeyedResourceLocks::held_locks_count(self, run_id)
    }
}

struct ActiveResourceLockLease {
    locks: Arc<KeyedResourceLocks>,
    run_id: Option<String>,
    key: String,
    guard: AsyncMutex<Option<EitherLockGuard>>,
}

impl TaskResourceLockLease for ActiveResourceLockLease {
    fn release_before_ask<'a>(&'a self) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            let mut slot = self.guard.lock().await;
            drop(slot.take());
        })
    }

    fn reacquire_after_ask<'a>(&'a self) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            let new_guard = match &self.run_id {
                Some(rid) => EitherLockGuard::Tracked {
                    _guard: self.locks.lock_key_for_run(rid, &self.key).await,
                },
                None => EitherLockGuard::Plain {
                    _guard: self.locks.lock_key(&self.key).await,
                },
            };
            let mut slot = self.guard.lock().await;
            *slot = Some(new_guard);
        })
    }
}

/// Scoped context used to compute narrow M14 resource lock keys.
#[derive(Debug, Clone, Copy, Default)]
pub struct ResourceLockScope<'a> {
    pub conversation_id: &'a str,
    pub browser_space_id: Option<&'a str>,
    pub browser_page_label: Option<&'a str>,
    pub workspace_write_root: Option<&'a str>,
    pub default_palace_id: Option<&'a str>,
}

/// Share the same lock for direct edits and model tools targeting one worktree.
pub fn workspace_write_lock_key(root: &str) -> String {
    format!("workspace:worktree:{root}")
}

/// Order-only keys never take a resource lock; they only order tasks inside one batch, like a
/// reader/writer queue per scope: a write waits for every earlier read and write, a read waits for
/// earlier writes, and reads between two writes run together (BATCH-ORDER-01/02). Each workspace
/// write still takes the `workspace:worktree:{root}` lock while it executes, so nothing is held
/// across an Ask (Card 4.4).
const ORDER_ONLY_PREFIX: &str = "order:";
const ORDER_READ_PREFIX: &str = "order-read:";

enum OrderRole<'a> {
    Read(&'a str),
    Write(&'a str),
}

fn order_role(key: &str) -> Option<OrderRole<'_>> {
    if let Some(scope) = key.strip_prefix(ORDER_READ_PREFIX) {
        return Some(OrderRole::Read(scope));
    }
    key.strip_prefix(ORDER_ONLY_PREFIX).map(OrderRole::Write)
}

/// Pending reads and the latest write of one order scope while a batch is being scheduled.
#[derive(Default)]
struct OrderLane {
    last_write: Option<watch::Receiver<bool>>,
    reads_since_write: Vec<watch::Receiver<bool>>,
}

/// Derives the M14 resource lock key for a tool call:
/// - Browser: `browser:space:{sid}:page:{label}` (per-page parallelism inside one space)
/// - Workspace reads (`workspace_read_file`, `workspace_glob`, `workspace_grep`): unlocked (`None`)
/// - Workspace writes & terminal: locked per sub-run worktree (`workspace:worktree:{root}`); without a
///   known root, ordered within the batch per conversation (`order:workspace:conv:{id}`, no lock)
/// - Memory writes (`remember`): `memory:write:{palace}`
/// - SSH (`ssh_exec`): `ssh:host:{alias}`
pub fn extract_resource_lock_key_scoped(
    tc: &ToolCallRequest,
    scope: &ResourceLockScope<'_>,
) -> Option<String> {
    let parsed: Option<Value> = match serde_json::from_str(&tc.arguments) {
        Ok(v) => Some(v),
        Err(_) => None,
    };
    let exec = registry::lookup(&tc.name).map(|tool| tool.exec)?;
    match exec {
        ToolExecutor::Context(ContextTool::Browser) => {
            let arg_space = parsed
                .as_ref()
                .and_then(|v| v.get("space_id").or_else(|| v.get("spaceId")))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let sid = scope.browser_space_id.or(arg_space);
            let label = match scope
                .browser_page_label
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(l) => l,
                None => "p1",
            };
            match sid {
                Some(s) => Some(format!("browser:space:{s}:page:{label}")),
                None => Some(format!(
                    "browser:conv:{}:page:{label}",
                    scope.conversation_id
                )),
            }
        }
        ToolExecutor::Context(ContextTool::Ssh) => {
            let profile_id = match parsed
                .as_ref()
                .and_then(|v| v.get("profile_id").or_else(|| v.get("profileId")))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(id) => id,
                None => "default",
            };
            Some(format!("ssh:host:{profile_id}"))
        }
        ToolExecutor::Context(ContextTool::Remember) => {
            let palace = parsed
                .as_ref()
                .and_then(|v| v.get("palace").or_else(|| v.get("palace_id")))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or(scope.default_palace_id);
            match palace {
                Some(pid) => Some(format!("memory:write:{pid}")),
                None => Some(format!("memory:write:{}", scope.conversation_id)),
            }
        }
        // Reads take no lock; without a known root they follow earlier writes in the batch.
        ToolExecutor::Workspace(WorkspaceOp::Read | WorkspaceOp::Glob | WorkspaceOp::Grep) => {
            match scope
                .workspace_write_root
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(_) => None,
                None => Some(format!(
                    "{ORDER_READ_PREFIX}workspace:conv:{}",
                    scope.conversation_id
                )),
            }
        }
        ToolExecutor::Plan => Some(format!("plan:conv:{}", scope.conversation_id)),
        ToolExecutor::Workspace(WorkspaceOp::Edit | WorkspaceOp::Write | WorkspaceOp::Terminal) => {
            match scope
                .workspace_write_root
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(root) => Some(workspace_write_lock_key(root)),
                // BATCH-ORDER-01: same-file edits must apply in the order the model wrote them.
                None => Some(format!(
                    "{ORDER_ONLY_PREFIX}workspace:conv:{}",
                    scope.conversation_id
                )),
            }
        }
        ToolExecutor::Computer => Some("computer:host".to_string()),
        ToolExecutor::Context(
            ContextTool::FetchRef | ContextTool::Retrieve | ContextTool::RequestCapability,
        )
        | ToolExecutor::Delegate
        | ToolExecutor::LoadSkill => None,
    }
}

/// Derives the resource lock key for a tool call using conversation-level defaults.
/// Scheduling keys for one batch item: `lock` is held while the item runs, and items sharing
/// `order` start in submission order, each after the previous one finished.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BatchKey {
    pub lock: Option<String>,
    pub order: Option<String>,
}

impl From<Option<String>> for BatchKey {
    /// An order-only key (`order:` / `order-read:`) orders the item without taking a lock.
    fn from(key: Option<String>) -> Self {
        match key {
            Some(order) if order_role(&order).is_some() => Self {
                lock: None,
                order: Some(order),
            },
            lock => Self {
                order: lock.clone(),
                lock,
            },
        }
    }
}

/// Batch keys for a model tool call. Workspace writes and terminal commands whose root is only
/// resolved by the workspace executor (which takes the worktree lock itself) still run in the
/// model's emission order within one conversation, and reads follow earlier writes, so no call
/// observes a later edit of its turn (BATCH-ORDER-01/02).
pub fn batch_key_scoped(tc: &ToolCallRequest, scope: &ResourceLockScope<'_>) -> BatchKey {
    extract_resource_lock_key_scoped(tc, scope).into()
}

pub(crate) async fn run_with_optional_resource_lock<R, Fut>(
    locks: Arc<KeyedResourceLocks>,
    run_id: Option<String>,
    key: Option<String>,
    fut: Fut,
) -> R
where
    Fut: Future<Output = R>,
{
    match key.filter(|k| order_role(k).is_none()) {
        Some(k) => {
            let initial = match &run_id {
                Some(rid) => EitherLockGuard::Tracked {
                    _guard: locks.lock_key_for_run(rid, &k).await,
                },
                None => EitherLockGuard::Plain {
                    _guard: locks.lock_key(&k).await,
                },
            };
            let lease: Arc<dyn TaskResourceLockLease> = Arc::new(ActiveResourceLockLease {
                locks,
                run_id,
                key: k,
                guard: AsyncMutex::new(Some(initial)),
            });
            scope_ask_lock_lease(lease, fut).await
        }
        None => fut.await,
    }
}

/// Runs a batch of indexed tasks concurrently up to `cap`, serializing same-key tasks via `locks`,
/// and ALWAYS returning `Result<R, String>` in exact original index order without ever panicking
/// via `.expect` if a worker task panics (M14 / Card 4.2).
pub async fn run_indexed_batch_resilient<K, T, R, F, Fut>(
    items: Vec<(K, T)>,
    cap: usize,
    locks: Arc<KeyedResourceLocks>,
    run_id: Option<String>,
    worker: F,
) -> Vec<Result<R, String>>
where
    K: Into<BatchKey>,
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
    let sem = Arc::new(Semaphore::new(effective_cap));
    let worker = Arc::new(worker);
    let mut handles = Vec::with_capacity(total);
    let mut key_tails: HashMap<String, oneshot::Receiver<()>> = HashMap::new();
    let mut order_lanes: HashMap<String, OrderLane> = HashMap::new();
    let mut serial_tail = None;

    for (idx, (keys, item)) in items.into_iter().enumerate() {
        let BatchKey { lock: key, order } = keys.into();
        let sem_c = Arc::clone(&sem);
        let locks_c = Arc::clone(&locks);
        let worker_c = Arc::clone(&worker);
        let run_id_c = run_id.clone();
        // Run every worker on its own Tokio task, including one-item batches.
        // A serial batch preserves submission order even across different resource keys.
        let mut order_waits: Vec<watch::Receiver<bool>> = Vec::new();
        let mut order_done: Option<watch::Sender<bool>> = None;
        let (prev_rx, next_tx) = if effective_cap == 1 {
            let (tx, rx) = oneshot::channel();
            (serial_tail.replace(rx), Some(tx))
        } else if let Some(role) = order.as_deref().and_then(order_role) {
            let (tx, rx) = watch::channel(false);
            order_done = Some(tx);
            match role {
                OrderRole::Write(scope) => {
                    let lane = order_lanes.entry(scope.to_owned()).or_default();
                    order_waits.extend(lane.last_write.replace(rx));
                    order_waits.append(&mut lane.reads_since_write);
                }
                OrderRole::Read(scope) => {
                    let lane = order_lanes.entry(scope.to_owned()).or_default();
                    order_waits.extend(lane.last_write.clone());
                    lane.reads_since_write.push(rx);
                }
            }
            (None, None)
        } else if let Some(k) = &order {
            let (tx, rx) = oneshot::channel();
            (key_tails.insert(k.clone(), rx), Some(tx))
        } else {
            (None, None)
        };
        handles.push((
            idx,
            tokio::spawn(async move {
                if let Some(rx) = prev_rx {
                    let _prev_done = rx.await;
                }
                // A dropped sender (the earlier task panicked) also releases the wait.
                for mut earlier in order_waits {
                    let _earlier_done = earlier.wait_for(|done| *done).await.is_ok();
                }
                let permit = match sem_c.acquire_owned().await {
                    Ok(p) => p,
                    Err(err) => {
                        if let Some(tx) = next_tx {
                            let _notified = tx.send(());
                        }
                        if let Some(done) = order_done {
                            let _notified = done.send(true);
                        }
                        return Err(format!("batch concurrency semaphore closed: {err}"));
                    }
                };
                let out =
                    run_with_optional_resource_lock(locks_c, run_id_c, key, worker_c(idx, item))
                        .await;
                drop(permit);
                if let Some(tx) = next_tx {
                    let _notified = tx.send(());
                }
                if let Some(done) = order_done {
                    let _notified = done.send(true);
                }
                Ok(out)
            }),
        ));
    }

    let mut ordered: Vec<Result<R, String>> = Vec::with_capacity(total);
    for (_idx, handle) in handles {
        match handle.await {
            Ok(inner) => ordered.push(inner),
            Err(join_err) => ordered.push(Err(format!("batch worker task failed: {join_err}"))),
        }
    }
    ordered
}

enum EitherLockGuard {
    Plain { _guard: KeyedLockGuard },
    Tracked { _guard: TrackedResourceLockGuard },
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

    fn tracked_keys(locks: &KeyedResourceLocks) -> usize {
        locks.locks.lock().expect("lock table").len()
    }

    /// DRV-03: a key's mutex leaves the table once nobody holds or waits for it, so the table
    /// does not grow with every conversation, page and worktree ever used; a waiter still gets
    /// the same mutex and the key stays serialized while it waits.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn released_keys_leave_the_lock_table_and_waiters_stay_serialized() {
        let locks = Arc::new(KeyedResourceLocks::new());
        for n in 0..50 {
            drop(locks.lock_key(&format!("plan:conv:{n}")).await);
            drop(
                locks
                    .lock_key_for_run("run-1", &format!("browser:close:{n}"))
                    .await,
            );
        }
        assert_eq!(tracked_keys(&locks), 0, "released keys stay in the table");

        let first = locks.lock_key("git:merge:/repo").await;
        let (tx, rx) = oneshot::channel();
        let locks_c = Arc::clone(&locks);
        let waiter = tokio::spawn(async move {
            let guard = locks_c.lock_key("git:merge:/repo").await;
            tx.send(()).expect("report acquired");
            drop(guard);
        });
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(
            !waiter.is_finished(),
            "the waiter ran while the key was held"
        );
        drop(first);
        rx.await.expect("waiter acquired after release");
        waiter.await.expect("waiter task");
        assert_eq!(tracked_keys(&locks), 0);
    }

    /// BENCH-R13B: one model turn's edits to the same file must apply in emission order even when
    /// the workspace root is resolved later by the workspace executor; otherwise an earlier
    /// ambiguous edit can observe a later edit's result and silently apply to one match.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn same_conversation_workspace_writes_run_in_emission_order() {
        let calls: Vec<ToolCallRequest> = ["first", "second"]
            .iter()
            .map(|id| ToolCallRequest {
                id: (*id).to_owned(),
                name: "workspace_edit_file".to_owned(),
                arguments: r#"{"path":"src/app.rs","old_string":"a","new_string":"b"}"#.to_owned(),
            })
            .collect();
        let scope = ResourceLockScope {
            conversation_id: "conv-1",
            ..ResourceLockScope::default()
        };
        let items = calls
            .into_iter()
            .map(|tc| (batch_key_scoped(&tc, &scope), tc))
            .collect();
        let applied = Arc::new(StdMutex::new(Vec::new()));
        let applied_c = Arc::clone(&applied);
        run_indexed_batch_resilient(
            items,
            DEFAULT_TOOL_CONCURRENCY,
            Arc::new(KeyedResourceLocks::new()),
            Some("run-1".to_owned()),
            move |idx, tc: ToolCallRequest| {
                let applied = Arc::clone(&applied_c);
                async move {
                    if idx == 0 {
                        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                    }
                    applied.lock().expect("applied").push(tc.id);
                }
            },
        )
        .await;
        assert_eq!(
            *applied.lock().expect("applied"),
            vec!["first".to_owned(), "second".to_owned()]
        );
    }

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

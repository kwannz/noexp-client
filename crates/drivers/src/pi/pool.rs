//! 职责：管理受硬上限（`<= 4`）约束的 `pi` 温进程池（`PiProcessPool`），提供 LRU 空闲驱逐、FIFO 背压等待队列与空闲 RSS 软上限回收。
//! 边界与依赖：位于 `crates/drivers/src/pi`，编排 `SessionFileLock` 与 `PiProcess`；仅依赖 `tokio::sync` 与标准库。
//! 核心不变量/约束：严格锁顺序 `SessionFileLock` -> 池信号量许可 -> 内部状态锁（根除 `delegate` 子回合死锁）；任何时刻存活进程总数 `reserved_active + idle.len() <= max_processes <= 4`；异常 Drop 绝不回池脏进程。

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use kernel::AppResult;

use super::error::PiError;
use super::lock::SessionFileLock;
use super::sandbox::{PiLaunchSpec, PiSessionTarget};
use super::transport::{PiBridgeHandler, PiProcess};

/// Architectural upper bound on concurrent live `pi` processes (`ADR-018`).
pub const MAX_PI_POOL_PROCESSES: usize = 4;
/// Default RSS threshold (`512 MiB`) above which an idle `pi` process is recycled instead of parked warm.
pub const DEFAULT_IDLE_RSS_SOFT_CAP_BYTES: u64 = 512 * 1024 * 1024;

/// Tunable bounds for `PiProcessPool` (`max_processes` is always clamped to `1..=4`).
#[derive(Debug, Clone)]
pub struct PiPoolConfig {
    pub max_processes: usize,
    pub max_waiters: usize,
    pub acquire_timeout: Duration,
    pub session_lock_timeout: Duration,
    pub idle_rss_soft_cap_bytes: u64,
    pub shutdown_grace: Duration,
}

impl Default for PiPoolConfig {
    fn default() -> Self {
        Self {
            max_processes: MAX_PI_POOL_PROCESSES,
            max_waiters: 32,
            acquire_timeout: Duration::from_secs(30),
            session_lock_timeout: Duration::from_secs(15),
            idle_rss_soft_cap_bytes: DEFAULT_IDLE_RSS_SOFT_CAP_BYTES,
            shutdown_grace: Duration::from_secs(1),
        }
    }
}

impl PiPoolConfig {
    pub fn effective_max_processes(&self) -> usize {
        self.max_processes.clamp(1, MAX_PI_POOL_PROCESSES)
    }
}

/// Observable pool capacity, eviction, and RSS telemetry snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiPoolTelemetry {
    pub max_processes: usize,
    pub active_leases: usize,
    pub idle_processes: usize,
    pub live_processes: usize,
    pub waiting_callers: usize,
    pub total_spawns: u64,
    pub warm_hits: u64,
    pub lru_evictions: u64,
    pub rss_evictions: u64,
    pub rss_bytes_by_session: BTreeMap<String, u64>,
}

struct IdleSlot {
    session_key: String,
    spec_fingerprint: PiLaunchSpec,
    process: PiProcess,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlotKind {
    Persistent,
    Ephemeral,
}

struct PoolInnerState {
    reserved_active: usize,
    ephemeral_active: usize,
    idle_lru: VecDeque<IdleSlot>,
    rss_by_session: BTreeMap<String, u64>,
    closed: bool,
}

struct PoolShared {
    config: PiPoolConfig,
    max_processes: usize,
    permits: Arc<Semaphore>,
    ephemeral_permits: Arc<Semaphore>,
    waiting_callers: AtomicUsize,
    total_spawns: AtomicU64,
    warm_hits: AtomicU64,
    lru_evictions: AtomicU64,
    rss_evictions: AtomicU64,
    state: StdMutex<PoolInnerState>,
}

impl PoolShared {
    fn lock_state(&self) -> std::sync::MutexGuard<'_, PoolInnerState> {
        match self.state.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    async fn acquire_semaphore_permit(
        &self,
        sem: &Arc<Semaphore>,
    ) -> AppResult<OwnedSemaphorePermit> {
        if let Ok(permit) = Arc::clone(sem).try_acquire_owned() {
            return Ok(permit);
        }
        let _wait_guard =
            WaiterCounterGuard::enter(&self.waiting_callers, self.config.max_waiters)?;
        match tokio::time::timeout(self.config.acquire_timeout, Arc::clone(sem).acquire_owned())
            .await
        {
            Ok(Ok(permit)) => Ok(permit),
            Ok(Err(_)) => Err(PiError::PoolExhausted {
                detail: "pi process pool is shut down".to_string(),
            }
            .into()),
            Err(_) => Err(PiError::PoolExhausted {
                detail: format!(
                    "timed out after {}ms waiting for a free pi pool slot (cap={})",
                    self.config.acquire_timeout.as_millis(),
                    self.max_processes
                ),
            }
            .into()),
        }
    }
}

struct WaiterCounterGuard<'a> {
    counter: &'a AtomicUsize,
}

impl<'a> WaiterCounterGuard<'a> {
    fn enter(counter: &'a AtomicUsize, max_waiters: usize) -> Result<Self, PiError> {
        let prev = counter.fetch_add(1, Ordering::SeqCst);
        if prev >= max_waiters {
            counter.fetch_sub(1, Ordering::SeqCst);
            return Err(PiError::PoolExhausted {
                detail: format!(
                    "pi pool backpressure queue is full ({max_waiters} callers already waiting)"
                ),
            });
        }
        Ok(Self { counter })
    }
}

impl Drop for WaiterCounterGuard<'_> {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Owned cancellation-safe RAII guard holding an active slot counter (`reserved_active` or
/// `ephemeral_active`) across both `acquire()` and `PiPoolLease::release()` `.await` points.
struct OwnedActiveReservation {
    pool: Option<Arc<PoolShared>>,
    kind: SlotKind,
}

impl OwnedActiveReservation {
    fn enter(pool: &Arc<PoolShared>, state: &mut PoolInnerState, kind: SlotKind) -> Self {
        match kind {
            SlotKind::Persistent => state.reserved_active += 1,
            SlotKind::Ephemeral => state.ephemeral_active += 1,
        }
        Self {
            pool: Some(Arc::clone(pool)),
            kind,
        }
    }

    fn release_in_locked(&mut self, state: &mut PoolInnerState) {
        if self.pool.take().is_some() {
            match self.kind {
                SlotKind::Persistent => {
                    state.reserved_active = state.reserved_active.saturating_sub(1);
                }
                SlotKind::Ephemeral => {
                    state.ephemeral_active = state.ephemeral_active.saturating_sub(1);
                }
            }
        }
    }

    fn release(&mut self) {
        if let Some(pool) = self.pool.take() {
            let mut state = pool.lock_state();
            match self.kind {
                SlotKind::Persistent => {
                    state.reserved_active = state.reserved_active.saturating_sub(1);
                }
                SlotKind::Ephemeral => {
                    state.ephemeral_active = state.ephemeral_active.saturating_sub(1);
                }
            }
        }
    }
}

impl Drop for OwnedActiveReservation {
    fn drop(&mut self) {
        self.release();
    }
}

/// Bounded warm pool of confined `pi --mode rpc` processes (`<= 4` persistent warm processes,
/// plus an isolated ephemeral sub-run budget preventing parent->`delegate` self-deadlock).
#[derive(Clone)]
pub struct PiProcessPool {
    shared: Arc<PoolShared>,
}

impl PiProcessPool {
    pub fn new(config: PiPoolConfig) -> Self {
        let max_processes = config.effective_max_processes();
        Self {
            shared: Arc::new(PoolShared {
                config,
                max_processes,
                permits: Arc::new(Semaphore::new(max_processes)),
                ephemeral_permits: Arc::new(Semaphore::new(max_processes)),
                waiting_callers: AtomicUsize::new(0),
                total_spawns: AtomicU64::new(0),
                warm_hits: AtomicU64::new(0),
                lru_evictions: AtomicU64::new(0),
                rss_evictions: AtomicU64::new(0),
                state: StdMutex::new(PoolInnerState {
                    reserved_active: 0,
                    ephemeral_active: 0,
                    idle_lru: VecDeque::new(),
                    rss_by_session: BTreeMap::new(),
                    closed: false,
                }),
            }),
        }
    }

    /// Acquires an exclusive lease for `session_key`, reusing a warm `pi` process on hit or LRU-evicting before cold spawn.
    // integration-test-hook: crates/drivers/tests/pi_pool_and_lock_tests.rs exercises warm hits, LRU eviction, and backpressure.
    pub async fn acquire(
        &self,
        session_key: impl Into<String>,
        spec: PiLaunchSpec,
        bridge_handler: Option<PiBridgeHandler>,
    ) -> AppResult<PiPoolLease> {
        let session_key = session_key.into();
        if matches!(spec.session, PiSessionTarget::Ephemeral) {
            return self
                .acquire_ephemeral_inner(session_key, spec, bridge_handler)
                .await;
        }

        // Lock-order invariant #1: acquire per-session file lock BEFORE taking a pool semaphore permit.
        let session_lock = match spec.session.session_file() {
            Some(path) => {
                Some(SessionFileLock::acquire(path, self.shared.config.session_lock_timeout).await?)
            }
            None => None,
        };

        // Lock-order invariant #2: acquire bounded persistent pool permit.
        let permit = self
            .shared
            .acquire_semaphore_permit(&self.shared.permits)
            .await?;

        // Lock-order invariant #3: reserve active slot under `OwnedActiveReservation` and select warm hit or LRU victims.
        let mut dead_or_evicted: Vec<IdleSlot> = Vec::new();
        let mut warm_hit: Option<PiProcess> = None;
        let reservation = {
            let mut state = self.shared.lock_state();
            if state.closed {
                return Err(PiError::PoolExhausted {
                    detail: "pi process pool is shut down".to_string(),
                }
                .into());
            }

            let mut cursor = 0;
            while cursor < state.idle_lru.len() {
                if !state.idle_lru[cursor].process.is_alive() {
                    if let Some(dead) = state.idle_lru.remove(cursor) {
                        dead_or_evicted.push(dead);
                    }
                } else {
                    cursor += 1;
                }
            }

            if let Some(pos) = state
                .idle_lru
                .iter()
                .position(|slot| slot.session_key == session_key)
            {
                if let Some(matched) = state.idle_lru.remove(pos) {
                    if matched.spec_fingerprint == spec && matched.process.is_alive() {
                        warm_hit = Some(matched.process);
                    } else {
                        dead_or_evicted.push(matched);
                    }
                }
            }

            let guard =
                OwnedActiveReservation::enter(&self.shared, &mut state, SlotKind::Persistent);
            if warm_hit.is_none() {
                while state.reserved_active + state.idle_lru.len() > self.shared.max_processes {
                    let Some(oldest) = state.idle_lru.pop_front() else {
                        break;
                    };
                    self.shared.lru_evictions.fetch_add(1, Ordering::Relaxed);
                    dead_or_evicted.push(oldest);
                }
            }
            guard
        };

        for victim in dead_or_evicted {
            victim
                .process
                .shutdown_gracefully(self.shared.config.shutdown_grace)
                .await;
        }

        if let Some(proc) = warm_hit {
            self.shared.warm_hits.fetch_add(1, Ordering::Relaxed);
            proc.set_bridge_handler(bridge_handler);
            proc.clear_buffered_events().await;
            return Ok(PiPoolLease {
                pool: Arc::clone(&self.shared),
                session_key,
                spec_fingerprint: spec,
                process: Some(proc),
                active_reservation: reservation,
                session_lock,
                permit: Some(permit),
                reused_warm: true,
            });
        }

        let spawned = PiProcess::spawn(&spec, bridge_handler)?;
        self.shared.total_spawns.fetch_add(1, Ordering::Relaxed);
        if let Some(rss) = spawned.read_rss_bytes().await {
            let mut state = self.shared.lock_state();
            state.rss_by_session.insert(session_key.clone(), rss);
        }

        Ok(PiPoolLease {
            pool: Arc::clone(&self.shared),
            session_key,
            spec_fingerprint: spec,
            process: Some(spawned),
            active_reservation: reservation,
            session_lock,
            permit: Some(permit),
            reused_warm: false,
        })
    }

    async fn acquire_ephemeral_inner(
        &self,
        session_key: String,
        spec: PiLaunchSpec,
        bridge_handler: Option<PiBridgeHandler>,
    ) -> AppResult<PiPoolLease> {
        let permit = self
            .shared
            .acquire_semaphore_permit(&self.shared.ephemeral_permits)
            .await?;
        let reservation = {
            let mut state = self.shared.lock_state();
            if state.closed {
                return Err(PiError::PoolExhausted {
                    detail: "pi process pool is shut down".to_string(),
                }
                .into());
            }
            OwnedActiveReservation::enter(&self.shared, &mut state, SlotKind::Ephemeral)
        };
        let spawned = PiProcess::spawn(&spec, bridge_handler)?;
        self.shared.total_spawns.fetch_add(1, Ordering::Relaxed);
        Ok(PiPoolLease {
            pool: Arc::clone(&self.shared),
            session_key,
            spec_fingerprint: spec,
            process: Some(spawned),
            active_reservation: reservation,
            session_lock: None,
            permit: Some(permit),
            reused_warm: false,
        })
    }

    /// Returns a point-in-time snapshot of live processes, backpressure waiters, evictions, and RSS telemetry.
    // integration-test-hook: crates/drivers/tests/pi_pool_and_lock_tests.rs asserts <=4 cap, evictions, and RSS telemetry.
    pub fn telemetry(&self) -> PiPoolTelemetry {
        let state = self.shared.lock_state();
        let active_leases = state.reserved_active + state.ephemeral_active;
        let idle_processes = state.idle_lru.len();
        PiPoolTelemetry {
            max_processes: self.shared.max_processes,
            active_leases,
            idle_processes,
            live_processes: active_leases + idle_processes,
            waiting_callers: self.shared.waiting_callers.load(Ordering::SeqCst),
            total_spawns: self.shared.total_spawns.load(Ordering::Relaxed),
            warm_hits: self.shared.warm_hits.load(Ordering::Relaxed),
            lru_evictions: self.shared.lru_evictions.load(Ordering::Relaxed),
            rss_evictions: self.shared.rss_evictions.load(Ordering::Relaxed),
            rss_bytes_by_session: state.rss_by_session.clone(),
        }
    }

    /// Evicts and terminates all currently idle warm `pi` processes (e.g. after MCP plugin transitions or tampering).
    pub fn evict_idle_sync(&self) {
        let drained: Vec<IdleSlot> = {
            let mut state = self.shared.lock_state();
            state.idle_lru.drain(..).collect()
        };
        drop(drained);
    }

    /// Gracefully shuts down all warm idle processes and rejects future acquisitions.
    // integration-test-hook: crates/drivers/tests/pi_pool_and_lock_tests.rs drains warm pool cleanly at test end.
    pub async fn shutdown(&self) {
        let drained: Vec<IdleSlot> = {
            let mut state = self.shared.lock_state();
            state.closed = true;
            state.idle_lru.drain(..).collect()
        };
        self.shared.permits.close();
        self.shared.ephemeral_permits.close();
        for slot in drained {
            slot.process
                .shutdown_gracefully(self.shared.config.shutdown_grace)
                .await;
        }
    }
}

/// Exclusive lease of one `PiProcess` (plus its `SessionFileLock`).
/// Call [`PiPoolLease::release`] after a settled turn to return the process to the warm LRU pool;
/// dropping without calling `release` kills the process tree so unsettled state is never reused.
pub struct PiPoolLease {
    pool: Arc<PoolShared>,
    session_key: String,
    spec_fingerprint: PiLaunchSpec,
    process: Option<PiProcess>,
    active_reservation: OwnedActiveReservation,
    session_lock: Option<SessionFileLock>,
    permit: Option<OwnedSemaphorePermit>,
    reused_warm: bool,
}

impl PiPoolLease {
    // integration-test-hook: crates/drivers/tests/pi_pool_and_lock_tests.rs drives RPC over leased process.
    pub fn process(&self) -> &PiProcess {
        self.process
            .as_ref()
            .expect("PiPoolLease always holds a process until released or dropped")
    }

    // integration-test-hook: crates/drivers/tests/pi_pool_and_lock_tests.rs checks warm reuse vs cold spawn.
    pub fn reused_warm(&self) -> bool {
        self.reused_warm
    }

    /// Samples RSS and parks the healthy `PiProcess` into the warm LRU pool (or recycles it if over RSS soft cap).
    // integration-test-hook: crates/drivers/tests/pi_pool_and_lock_tests.rs returns settled processes to warm pool.
    pub async fn release(mut self) {
        let Some(proc) = self.process.take() else {
            return;
        };
        proc.set_bridge_handler(None);
        proc.clear_buffered_events().await;

        if self.active_reservation.kind == SlotKind::Ephemeral {
            self.active_reservation.release();
            proc.shutdown_gracefully(self.pool.config.shutdown_grace)
                .await;
            drop(self.permit.take());
            drop(self.session_lock.take());
            return;
        }

        let rss_opt = proc.read_rss_bytes().await;
        let over_rss = rss_opt.is_some_and(|rss| rss > self.pool.config.idle_rss_soft_cap_bytes);
        let healthy = proc.is_alive() && !over_rss;

        let mut to_shutdown: Option<PiProcess> = None;
        {
            let mut state = self.pool.lock_state();
            if let Some(rss) = rss_opt {
                state.rss_by_session.insert(self.session_key.clone(), rss);
            }
            self.active_reservation.release_in_locked(&mut state);

            if healthy && !state.closed && state.idle_lru.len() < self.pool.max_processes {
                state.idle_lru.push_back(IdleSlot {
                    session_key: self.session_key.clone(),
                    spec_fingerprint: self.spec_fingerprint.clone(),
                    process: proc,
                });
            } else {
                if over_rss {
                    self.pool.rss_evictions.fetch_add(1, Ordering::Relaxed);
                }
                to_shutdown = Some(proc);
            }
        }

        if let Some(victim) = to_shutdown {
            victim
                .shutdown_gracefully(self.pool.config.shutdown_grace)
                .await;
        }
        drop(self.permit.take());
        drop(self.session_lock.take());
    }
}

impl Drop for PiPoolLease {
    fn drop(&mut self) {
        if let Some(dirty_proc) = self.process.take() {
            // Lease dropped without `.release().await` (error/cancel/panic): kill dirty tree immediately.
            drop(dirty_proc);
        }
        // Always decrement active reservation BEFORE releasing semaphore permit!
        self.active_reservation.release();
        drop(self.permit.take());
        drop(self.session_lock.take());
    }
}

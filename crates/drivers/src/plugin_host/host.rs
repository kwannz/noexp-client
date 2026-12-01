//! Out-of-process MCP stdio plugin host (Section 6.9 / M15).
//!
//! Enforces:
//! - Lazy start on first tool call & resident reuse (no startup spawn)
//! - 10-minute idle process reclamation (configurable for tests)
//! - 1 automatic crash restart on the next call; explicit error if restart fails
//! - JSON-RPC `id` multiplexing without any per-plugin global serialization lock
//! - Strict 1:1 request-response invariant (duplicate/unregistered `id` logs defect, stops & disables)
//! - Strict `env_clear()` + baseline `PATH`/`HOME` + `manifest.env_allowlist`
//! - Manifest & entry-file SHA-256 tamper detection (`PLG-010`)
//! - Untrusted tool description sanitization & truncation (Section 6.4 L400)

use std::collections::{HashMap, HashSet};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::process::Command;
use tokio::sync::{watch, Mutex, RwLock};

use kernel::{
    AppError, AppResult, ErrorClass, HealthCheckItem, HealthCheckStatus, HealthProbe, LogSink,
    PluginHost, PluginManifest, PluginRecord, PluginStatus, PluginToolInfo,
};

use super::hash::{stamp_manifest_hashes, verify_entry_with_stamp_blocking, IntegrityCheck};
pub use super::process::{baseline_env_keys_for_platform, build_plugin_env};
use super::process::{lock_instant, touch_instant, DefectCallback, ExitCallback, PluginProcess};
use super::rpc::extract_tool_call_error;

pub const DEFAULT_PLUGIN_RPC_TIMEOUT_MS: u64 = 10_000;
pub const DEFAULT_PLUGIN_IDLE_TIMEOUT_SECS: u64 = 600;
const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Clone)]
struct CachedPluginTools {
    manifest_hash: String,
    entry_hash: String,
    tools: Vec<PluginToolInfo>,
}

#[derive(Debug, Default)]
struct HostLifecycleState {
    crashed_plugins: HashSet<String>,
    restart_exhausted: HashSet<String>,
    defect_disabled: HashMap<String, String>,
}

pub type PluginDefectListener = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// Production out-of-process MCP stdio plugin host implementing `kernel::PluginHost` & `HealthProbe`.
#[derive(Clone)]
pub struct McpStdioPluginHost {
    processes: Arc<RwLock<HashMap<String, Arc<PluginProcess>>>>,
    tool_cache: Arc<RwLock<HashMap<String, CachedPluginTools>>>,
    start_locks: Arc<RwLock<HashMap<String, Arc<Mutex<()>>>>>,
    lifecycle: Arc<StdMutex<HostLifecycleState>>,
    next_instance_id: Arc<AtomicU64>,
    hash_compute_count: Arc<AtomicU64>,
    rpc_timeout: Duration,
    idle_timeout: Duration,
    env_overrides: Arc<HashMap<String, String>>,
    log_sink: Option<Arc<dyn LogSink>>,
    defect_listener: Arc<StdMutex<Option<PluginDefectListener>>>,
}

impl Default for McpStdioPluginHost {
    fn default() -> Self {
        Self::new()
    }
}

impl McpStdioPluginHost {
    pub fn new() -> Self {
        Self {
            processes: Arc::new(RwLock::new(HashMap::new())),
            tool_cache: Arc::new(RwLock::new(HashMap::new())),
            start_locks: Arc::new(RwLock::new(HashMap::new())),
            lifecycle: Arc::new(StdMutex::new(HostLifecycleState::default())),
            next_instance_id: Arc::new(AtomicU64::new(1)),
            hash_compute_count: Arc::new(AtomicU64::new(0)),
            rpc_timeout: Duration::from_millis(DEFAULT_PLUGIN_RPC_TIMEOUT_MS),
            idle_timeout: Duration::from_secs(DEFAULT_PLUGIN_IDLE_TIMEOUT_SECS),
            env_overrides: Arc::new(HashMap::new()),
            log_sink: None,
            defect_listener: Arc::new(StdMutex::new(None)),
        }
    }

    /// Attaches a unified `LogSink` for plugin defects, stderr lines, and notifications.
    pub fn with_log_sink(mut self, sink: Arc<dyn LogSink>) -> Self {
        self.log_sink = Some(sink);
        self
    }

    /// Registers a listener invoked immediately whenever a plugin triggers a `PLG-011` protocol
    /// defect (including asynchronous post-response duplicate JSON-RPC IDs), allowing the app
    /// composition root to persist `PluginStatus::Disabled` and invalidate snapshot caches.
    pub fn set_defect_listener(&self, listener: PluginDefectListener) {
        let mut guard = match self.defect_listener.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = Some(listener);
    }

    /// Clears all host-side fault/restart-exhaustion/defect-disabled flags for `plugin_id`
    /// when the user explicitly re-enables, re-registers, or deletes the plugin.
    pub fn clear_fault_state(&self, plugin_id: &str) {
        self.clear_all_fault_flags(plugin_id.trim());
    }

    // integration-test-hook: configures idle reclamation window in real-process M15 integration tests
    pub fn with_idle_timeout(mut self, timeout: Duration) -> Self {
        self.idle_timeout = timeout.max(Duration::from_millis(50));
        self
    }

    // integration-test-hook: observes SHA-256 recomputation count in Card 5.3 M15 integration tests
    pub fn hash_compute_count(&self) -> u64 {
        self.hash_compute_count.load(Ordering::Acquire)
    }

    // integration-test-hook: verifies per-plugin tools/list snapshot cache hit & invalidation in M15 tests
    pub async fn cached_tools_for_manifest(
        &self,
        manifest: &PluginManifest,
    ) -> Option<Vec<PluginToolInfo>> {
        let guard = self.tool_cache.read().await;
        let cached = guard.get(manifest.id.trim())?;
        if cached.manifest_hash == manifest.manifest_hash.trim()
            && cached.entry_hash == manifest.entry_hash.trim()
        {
            Some(cached.tools.clone())
        } else {
            None
        }
    }

    async fn store_cached_tools(&self, manifest: &PluginManifest, tools: &[PluginToolInfo]) {
        let mut guard = self.tool_cache.write().await;
        guard.insert(
            manifest.id.trim().to_string(),
            CachedPluginTools {
                manifest_hash: manifest.manifest_hash.trim().to_string(),
                entry_hash: manifest.entry_hash.trim().to_string(),
                tools: tools.to_vec(),
            },
        );
    }

    async fn invalidate_cached_tools(&self, plugin_id: &str) {
        let mut guard = self.tool_cache.write().await;
        guard.remove(plugin_id.trim());
    }

    #[cfg(test)]
    pub(crate) fn with_timeout(mut self, timeout: Duration) -> Self {
        self.rpc_timeout = timeout.max(Duration::from_millis(200));
        self
    }

    #[cfg(test)]
    pub(crate) fn with_env_overrides(mut self, overrides: HashMap<String, String>) -> Self {
        self.env_overrides = Arc::new(overrides);
        self
    }

    #[cfg(test)]
    pub(crate) async fn process_pid(&self, plugin_id: &str) -> Option<u32> {
        let proc = {
            let guard = self.processes.read().await;
            guard.get(plugin_id).cloned()
        }?;
        proc.pid
    }

    fn lock_lifecycle(&self) -> std::sync::MutexGuard<'_, HostLifecycleState> {
        match self.lifecycle.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn mark_crashed(&self, plugin_id: &str) {
        let mut state = self.lock_lifecycle();
        state.crashed_plugins.insert(plugin_id.to_string());
    }

    fn clear_crash_flags(&self, plugin_id: &str) {
        let mut state = self.lock_lifecycle();
        state.crashed_plugins.remove(plugin_id);
        state.restart_exhausted.remove(plugin_id);
    }

    fn clear_all_fault_flags(&self, plugin_id: &str) {
        let mut state = self.lock_lifecycle();
        state.crashed_plugins.remove(plugin_id);
        state.restart_exhausted.remove(plugin_id);
        state.defect_disabled.remove(plugin_id);
    }

    /// Returns the reason if a plugin was force-disabled due to a JSON-RPC protocol defect (`PLG-011`).
    pub fn defect_disabled_reason(&self, plugin_id: &str) -> Option<String> {
        let state = self.lock_lifecycle();
        state.defect_disabled.get(plugin_id).cloned()
    }

    fn is_crashed(&self, plugin_id: &str) -> bool {
        let state = self.lock_lifecycle();
        state.crashed_plugins.contains(plugin_id)
    }

    async fn get_start_lock(&self, plugin_id: &str) -> Arc<Mutex<()>> {
        {
            let guard = self.start_locks.read().await;
            if let Some(lock) = guard.get(plugin_id) {
                return Arc::clone(lock);
            }
        }
        let mut guard = self.start_locks.write().await;
        Arc::clone(
            guard
                .entry(plugin_id.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }

    fn build_process_callbacks(&self) -> (DefectCallback, ExitCallback) {
        let processes_defect = Arc::clone(&self.processes);
        let cache_defect = Arc::clone(&self.tool_cache);
        let lifecycle_defect = Arc::clone(&self.lifecycle);
        let listener_defect = Arc::clone(&self.defect_listener);
        let on_defect: DefectCallback = Arc::new(move |plugin_id, instance_id, reason| {
            {
                let mut state = match lifecycle_defect.lock() {
                    Ok(g) => g,
                    Err(p) => p.into_inner(),
                };
                state.defect_disabled.insert(plugin_id.clone(), reason.clone());
                state.crashed_plugins.remove(&plugin_id);
                state.restart_exhausted.remove(&plugin_id);
            }
            let listener = {
                let guard = match listener_defect.lock() {
                    Ok(g) => g,
                    Err(p) => p.into_inner(),
                };
                guard.clone()
            };
            if let Some(cb) = listener {
                cb(&plugin_id, &reason);
            }
            let procs = Arc::clone(&processes_defect);
            let cache = Arc::clone(&cache_defect);
            tokio::spawn(async move {
                let mut guard = procs.write().await;
                let matches = match guard.get(&plugin_id) {
                    Some(cur) => cur.instance_id == instance_id,
                    None => false,
                };
                if matches {
                    guard.remove(&plugin_id);
                }
                drop(guard);
                cache.write().await.remove(&plugin_id);
            });
        });

        let processes_exit = Arc::clone(&self.processes);
        let cache_exit = Arc::clone(&self.tool_cache);
        let lifecycle_exit = Arc::clone(&self.lifecycle);
        let on_exit: ExitCallback = Arc::new(move |plugin_id, instance_id, clean| {
            if !clean {
                let mut state = match lifecycle_exit.lock() {
                    Ok(g) => g,
                    Err(p) => p.into_inner(),
                };
                if !state.defect_disabled.contains_key(&plugin_id) {
                    state.crashed_plugins.insert(plugin_id.clone());
                }
            }
            let procs = Arc::clone(&processes_exit);
            let cache = Arc::clone(&cache_exit);
            tokio::spawn(async move {
                let mut guard = procs.write().await;
                let matches = match guard.get(&plugin_id) {
                    Some(cur) => cur.instance_id == instance_id,
                    None => false,
                };
                if matches {
                    guard.remove(&plugin_id);
                }
                drop(guard);
                cache.write().await.remove(&plugin_id);
            });
        });

        (on_defect, on_exit)
    }

    fn spawn_idle_watchdog(
        &self,
        plugin_id: String,
        instance_id: u64,
        last_activity: Arc<StdMutex<Instant>>,
        in_flight: Arc<AtomicUsize>,
        mut shutdown_rx: watch::Receiver<bool>,
    ) {
        let idle_timeout = self.idle_timeout;
        let processes = Arc::clone(&self.processes);
        tokio::spawn(async move {
            loop {
                if *shutdown_rx.borrow() {
                    break;
                }
                let remaining = {
                    let last = *lock_instant(&last_activity);
                    match (last + idle_timeout).checked_duration_since(Instant::now()) {
                        Some(dur) => dur,
                        None => Duration::ZERO,
                    }
                };
                if remaining.is_zero() {
                    if in_flight.load(Ordering::Acquire) == 0 {
                        let candidate = {
                            let guard = processes.read().await;
                            guard.get(&plugin_id).cloned()
                        };
                        let Some(proc) = candidate else {
                            break;
                        };
                        if proc.instance_id != instance_id {
                            break;
                        }
                        if in_flight.load(Ordering::Acquire) > 0 {
                            continue;
                        }
                        if lock_instant(&last_activity).elapsed() < idle_timeout {
                            continue;
                        }
                        tracing::info!(
                            module = "PLG",
                            plugin_id = %plugin_id,
                            idle_secs = idle_timeout.as_secs(),
                            "Reclaiming idle MCP stdio plugin process"
                        );
                        proc.stop_and_kill(true, None).await;
                        let mut write_guard = processes.write().await;
                        let matches_instance = match write_guard.get(&plugin_id) {
                            Some(cur) => cur.instance_id == instance_id,
                            None => false,
                        };
                        if matches_instance {
                            write_guard.remove(&plugin_id);
                        }
                        break;
                    }
                    let poll_delay = idle_timeout.min(Duration::from_millis(50));
                    tokio::select! {
                        changed = shutdown_rx.changed() => {
                            if changed.is_err() || *shutdown_rx.borrow() {
                                break;
                            }
                        }
                        () = tokio::time::sleep(poll_delay) => {}
                    }
                    continue;
                }

                tokio::select! {
                    changed = shutdown_rx.changed() => {
                        if changed.is_err() || *shutdown_rx.borrow() {
                            break;
                        }
                    }
                    () = tokio::time::sleep(remaining) => {}
                }
            }
        });
    }

    async fn install_running_plugin(&self, proc: Arc<PluginProcess>) -> Arc<PluginProcess> {
        let plugin_id = proc.manifest.id.clone();
        let instance_id = proc.instance_id;
        let last_activity = Arc::clone(&proc.last_activity);
        let in_flight = Arc::clone(&proc.in_flight);
        let shutdown_rx = proc.shutdown_tx.subscribe();

        {
            let mut guard = self.processes.write().await;
            guard.insert(plugin_id.clone(), Arc::clone(&proc));
        }
        self.spawn_idle_watchdog(plugin_id, instance_id, last_activity, in_flight, shutdown_rx);
        proc
    }

    async fn remove_if_same(&self, plugin_id: &str, expected: &Arc<PluginProcess>) {
        let mut guard = self.processes.write().await;
        let is_same = match guard.get(plugin_id) {
            Some(cur) => cur.instance_id == expected.instance_id,
            None => false,
        };
        if is_same {
            guard.remove(plugin_id);
        }
    }

    async fn ensure_running_for_call(
        &self,
        manifest: &PluginManifest,
    ) -> AppResult<(Arc<PluginProcess>, bool)> {
        let plugin_id = manifest.id.trim();
        if let Some(reason) = self.defect_disabled_reason(plugin_id) {
            return Err(AppError::coded(
                "PLG-011",
                ErrorClass::UserFixable,
                format!("Plugin '{plugin_id}' was disabled due to protocol defect: {reason}"),
            ));
        }

        if let Some(existing) = {
            let guard = self.processes.read().await;
            guard.get(plugin_id).cloned()
        } {
            if existing.is_alive_flag() && existing.check_exited().await.is_none() {
                return Ok((existing, false));
            }
            existing.stop_and_kill(false, None).await;
            self.remove_if_same(plugin_id, &existing).await;
            self.mark_crashed(plugin_id);
        }

        let start_lock = self.get_start_lock(plugin_id).await;
        let _start_guard = start_lock.lock().await;

        if let Some(reason) = self.defect_disabled_reason(plugin_id) {
            return Err(AppError::coded(
                "PLG-011",
                ErrorClass::UserFixable,
                format!("Plugin '{plugin_id}' was disabled due to protocol defect: {reason}"),
            ));
        }

        if let Some(existing) = {
            let guard = self.processes.read().await;
            guard.get(plugin_id).cloned()
        } {
            if existing.is_alive_flag() && existing.check_exited().await.is_none() {
                return Ok((existing, false));
            }
            existing.stop_and_kill(false, None).await;
            self.remove_if_same(plugin_id, &existing).await;
            self.mark_crashed(plugin_id);
        }

        let (was_crashed, exhausted) = {
            let state = self.lock_lifecycle();
            (
                state.crashed_plugins.contains(plugin_id),
                state.restart_exhausted.contains(plugin_id),
            )
        };

        if exhausted {
            return Err(AppError::coded(
                "PLG-004",
                ErrorClass::Transient,
                format!(
                    "Plugin '{plugin_id}' already failed its automatic restart after crashing; re-enable or inspect the plugin"
                ),
            ));
        }

        if was_crashed {
            tracing::warn!(
                module = "PLG",
                plugin_id = %plugin_id,
                "Attempting single automatic restart for crashed MCP plugin"
            );
        } else {
            tracing::info!(
                module = "PLG",
                plugin_id = %plugin_id,
                "Lazily starting enabled MCP stdio plugin on first tool call"
            );
        }

        match self.spawn_and_handshake(manifest).await {
            Ok((proc, tools)) => {
                self.store_cached_tools(&proc.manifest, &tools).await;
                let installed = self.install_running_plugin(proc).await;
                Ok((installed, was_crashed))
            }
            Err(err) => {
                if was_crashed {
                    let mut state = self.lock_lifecycle();
                    state.restart_exhausted.insert(plugin_id.to_string());
                }
                Err(err)
            }
        }
    }

    pub async fn verify_and_enforce_record(&self, record: &mut PluginRecord) -> AppResult<bool> {
        let (check, _stamp, recomputed) =
            verify_entry_with_stamp_blocking(record.manifest.clone(), None).await?;
        if recomputed {
            self.hash_compute_count.fetch_add(1, Ordering::AcqRel);
        }
        match check {
            IntegrityCheck::Valid => Ok(false),
            IntegrityCheck::Tampered { reason } => {
                self.stop_plugin(&record.manifest.id).await?;
                record.status = PluginStatus::Tampered;
                for tool in &mut record.tools {
                    tool.auto_approve = false;
                }
                record.last_error = Some(reason);
                Ok(true)
            }
        }
    }

    async fn spawn_and_handshake(
        &self,
        manifest: &PluginManifest,
    ) -> AppResult<(Arc<PluginProcess>, Vec<PluginToolInfo>)> {
        let plugin_id = manifest.id.trim();
        let command_bin = manifest.command.trim();
        if plugin_id.is_empty() || command_bin.is_empty() {
            return Err(AppError::coded(
                "PLG-001",
                ErrorClass::UserFixable,
                "Plugin manifest requires non-empty id and command",
            ));
        }

        let mut effective_manifest = manifest.clone();
        let entry_stamp = if effective_manifest.manifest_hash.trim().is_empty()
            || effective_manifest.entry_hash.trim().is_empty()
        {
            let mut m = effective_manifest.clone();
            let stamped = tokio::task::spawn_blocking(move || {
                stamp_manifest_hashes(&mut m)?;
                let stamp = super::hash::read_entry_file_stamp(std::path::Path::new(
                    m.entry_path.trim(),
                ))?;
                Ok::<_, AppError>((m, Some(stamp)))
            })
            .await
            .map_err(|join_err| {
                AppError::coded(
                    "PLG-002",
                    ErrorClass::Bug,
                    format!("Blocking manifest stamp task failed: {join_err}"),
                )
            })??;
            self.hash_compute_count.fetch_add(1, Ordering::AcqRel);
            effective_manifest = stamped.0;
            stamped.1
        } else {
            let (check, stamp, recomputed) =
                verify_entry_with_stamp_blocking(effective_manifest.clone(), None).await?;
            if recomputed {
                self.hash_compute_count.fetch_add(1, Ordering::AcqRel);
            }
            if let IntegrityCheck::Tampered { reason } = check {
                self.invalidate_cached_tools(plugin_id).await;
                return Err(AppError::coded("PLG-010", ErrorClass::UserFixable, reason));
            }
            stamp
        };

        let mut cmd = Command::new(command_bin);
        cmd.args(&effective_manifest.args)
            .env_clear()
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        for (key, val) in build_plugin_env(&effective_manifest, &self.env_overrides) {
            cmd.env(key, val);
        }

        let mut child = cmd.spawn().map_err(|err| {
            AppError::coded(
                "PLG-002",
                ErrorClass::UserFixable,
                format!(
                    "Failed to spawn MCP plugin '{}' ({}): {err}",
                    plugin_id, command_bin
                ),
            )
        })?;

        let pid = child.id();
        let stdin = child.stdin.take().ok_or_else(|| {
            AppError::coded(
                "PLG-002",
                ErrorClass::Bug,
                format!("Failed to capture stdin for plugin '{plugin_id}'"),
            )
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            AppError::coded(
                "PLG-002",
                ErrorClass::Bug,
                format!("Failed to capture stdout for plugin '{plugin_id}'"),
            )
        })?;
        let stderr = child.stderr.take().ok_or_else(|| {
            AppError::coded(
                "PLG-002",
                ErrorClass::Bug,
                format!("Failed to capture stderr for plugin '{plugin_id}'"),
            )
        })?;

        let instance_id = self.next_instance_id.fetch_add(1, Ordering::Relaxed);
        let (on_defect, on_exit) = self.build_process_callbacks();
        let proc = PluginProcess::spawn_multiplexed(
            instance_id,
            effective_manifest,
            entry_stamp,
            pid,
            child,
            stdin,
            stdout,
            stderr,
            self.log_sink.clone(),
            on_defect,
            on_exit,
        );

        let init_params = json!({
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "noexp", "version": "0.1.0" },
        });
        if let Err(err) = proc
            .send_request("initialize", init_params, self.rpc_timeout, None)
            .await
        {
            proc.stop_and_kill(true, None).await;
            return Err(err);
        }

        if let Err(err) = proc
            .send_notification("notifications/initialized", json!({}))
            .await
        {
            proc.stop_and_kill(true, None).await;
            return Err(err);
        }

        let tools = match proc.discover_tools_paginated(self.rpc_timeout).await {
            Ok(list) => list,
            Err(err) => {
                proc.stop_and_kill(true, None).await;
                return Err(err);
            }
        };

        touch_instant(&proc.last_activity);
        Ok((proc, tools))
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_on_process(
        &self,
        plugin_id: &str,
        proc: &Arc<PluginProcess>,
        tool_name: &str,
        args: Value,
        timeout: Duration,
        cancel_rx: Option<watch::Receiver<bool>>,
        was_crash_restart: bool,
    ) -> AppResult<Value> {
        if let Some(reason) = self.defect_disabled_reason(plugin_id) {
            return Err(AppError::coded(
                "PLG-011",
                ErrorClass::UserFixable,
                format!("Plugin '{plugin_id}' was disabled due to protocol defect: {reason}"),
            ));
        }

        let recorded_stamp = proc.recorded_entry_stamp();
        let (integrity, new_stamp, recomputed) =
            verify_entry_with_stamp_blocking(proc.manifest.clone(), recorded_stamp).await?;
        if recomputed {
            self.hash_compute_count.fetch_add(1, Ordering::AcqRel);
        }
        match integrity {
            IntegrityCheck::Tampered { reason } => {
                proc.stop_and_kill(true, None).await;
                self.remove_if_same(plugin_id, proc).await;
                self.invalidate_cached_tools(plugin_id).await;
                return Err(AppError::coded("PLG-010", ErrorClass::UserFixable, reason));
            }
            IntegrityCheck::Valid => {
                if recomputed {
                    proc.update_entry_stamp(new_stamp);
                }
            }
        }

        let params = json!({
            "name": tool_name,
            "arguments": args,
        });
        let result = proc
            .send_request("tools/call", params, timeout, cancel_rx)
            .await;

        match result {
            Ok(val) => {
                self.clear_crash_flags(plugin_id);
                if let Some(tool_err) = extract_tool_call_error(plugin_id, tool_name, &val) {
                    return Err(tool_err);
                }
                Ok(val)
            }
            Err(err) => {
                let is_cancelled = matches!(err, AppError::Cancelled(_));
                let is_timeout = err.code() == "PLG-007";
                let is_defect = err.code() == "PLG-011";
                if (is_cancelled || is_timeout) && !proc.is_alive_flag() {
                    self.remove_if_same(plugin_id, proc).await;
                    self.invalidate_cached_tools(plugin_id).await;
                    return Err(err);
                }
                let crashed =
                    !is_defect && !is_cancelled && !is_timeout && (err.code() == "PLG-004" || !proc.is_alive_flag());
                if crashed {
                    proc.stop_and_kill(false, None).await;
                    self.remove_if_same(plugin_id, proc).await;
                    self.mark_crashed(plugin_id);
                    if was_crash_restart {
                        let mut state = self.lock_lifecycle();
                        state.restart_exhausted.insert(plugin_id.to_string());
                    }
                }
                Err(err)
            }
        }
    }
}

#[async_trait]
impl PluginHost for McpStdioPluginHost {
    async fn start_and_discover(&self, manifest: &PluginManifest) -> AppResult<Vec<PluginToolInfo>> {
        self.stop_plugin(&manifest.id).await?;
        self.clear_all_fault_flags(&manifest.id);

        let (proc, tools) = self.spawn_and_handshake(manifest).await?;
        let plugin_id = proc.manifest.id.clone();

        tracing::info!(
            module = "PLG",
            code = "PLG-000",
            plugin_id = %plugin_id,
            tool_count = tools.len(),
            "Started MCP stdio plugin and discovered tools"
        );

        self.store_cached_tools(&proc.manifest, &tools).await;
        let _installed = self.install_running_plugin(proc).await;
        Ok(tools)
    }

    async fn stop_plugin(&self, plugin_id: &str) -> AppResult<()> {
        self.clear_crash_flags(plugin_id);
        self.invalidate_cached_tools(plugin_id).await;
        let removed = {
            let mut guard = self.processes.write().await;
            guard.remove(plugin_id)
        };
        if let Some(proc) = removed {
            proc.stop_and_kill(true, None).await;
        }
        Ok(())
    }

    async fn call_tool(&self, plugin_id: &str, tool_name: &str, args: Value) -> AppResult<Value> {
        if let Some(reason) = self.defect_disabled_reason(plugin_id) {
            return Err(AppError::coded(
                "PLG-011",
                ErrorClass::UserFixable,
                format!("Plugin '{plugin_id}' was disabled due to protocol defect: {reason}"),
            ));
        }

        let proc = {
            let guard = self.processes.read().await;
            guard.get(plugin_id).cloned()
        }
        .ok_or_else(|| {
            AppError::coded(
                "PLG-003",
                ErrorClass::UserFixable,
                format!("Plugin '{plugin_id}' is not running or has been disabled"),
            )
        })?;

        self.execute_on_process(
            plugin_id,
            &proc,
            tool_name,
            args,
            self.rpc_timeout,
            None,
            false,
        )
        .await
    }

    async fn call_tool_with_options(
        &self,
        manifest: &PluginManifest,
        tool_name: &str,
        args: Value,
        timeout: Option<Duration>,
        cancel_rx: Option<watch::Receiver<bool>>,
    ) -> AppResult<Value> {
        let effective_timeout = match timeout {
            Some(dur) => dur,
            None => self.rpc_timeout,
        };
        let (proc, was_crash_restart) = self.ensure_running_for_call(manifest).await?;
        self.execute_on_process(
            manifest.id.trim(),
            &proc,
            tool_name,
            args,
            effective_timeout,
            cancel_rx,
            was_crash_restart,
        )
        .await
    }

    async fn is_running(&self, plugin_id: &str) -> bool {
        let proc = {
            let guard = self.processes.read().await;
            guard.get(plugin_id).cloned()
        };
        let Some(proc) = proc else {
            return false;
        };

        if !proc.is_alive_flag() || proc.check_exited().await.is_some() {
            self.remove_if_same(plugin_id, &proc).await;
            if self.defect_disabled_reason(plugin_id).is_none() {
                self.mark_crashed(plugin_id);
            }
            return false;
        }
        true
    }

    async fn health_check_plugins(&self, enabled_ids: &[String]) -> AppResult<Vec<HealthCheckItem>> {
        let mut items = Vec::with_capacity(enabled_ids.len());
        for plugin_id in enabled_ids {
            if let Some(reason) = self.defect_disabled_reason(plugin_id) {
                items.push(HealthCheckItem {
                    subsystem: format!("plugin:{plugin_id}"),
                    status: HealthCheckStatus::Error,
                    error_code: Some("PLG-011".to_string()),
                    message: format!("Plugin '{plugin_id}' disabled due to protocol defect: {reason}"),
                });
                continue;
            }

            let proc = {
                let guard = self.processes.read().await;
                guard.get(plugin_id).cloned()
            };
            let Some(proc) = proc else {
                if self.is_crashed(plugin_id) {
                    items.push(HealthCheckItem {
                        subsystem: format!("plugin:{plugin_id}"),
                        status: HealthCheckStatus::Error,
                        error_code: Some("PLG-004".to_string()),
                        message: format!("Plugin '{plugin_id}' process crashed and is not running"),
                    });
                } else {
                    items.push(HealthCheckItem {
                        subsystem: format!("plugin:{plugin_id}"),
                        status: HealthCheckStatus::Ok,
                        error_code: None,
                        message: format!("Plugin '{plugin_id}' enabled (lazy start on first call)"),
                    });
                }
                continue;
            };

            if let Some(exit_reason) = proc.check_exited().await {
                self.remove_if_same(plugin_id, &proc).await;
                self.mark_crashed(plugin_id);
                items.push(HealthCheckItem {
                    subsystem: format!("plugin:{plugin_id}"),
                    status: HealthCheckStatus::Error,
                    error_code: Some("PLG-004".to_string()),
                    message: format!("Plugin '{plugin_id}' process crashed ({exit_reason})"),
                });
                continue;
            }

            let recorded_stamp = proc.recorded_entry_stamp();
            let (integrity, new_stamp, recomputed) =
                verify_entry_with_stamp_blocking(proc.manifest.clone(), recorded_stamp).await?;
            if recomputed {
                self.hash_compute_count.fetch_add(1, Ordering::AcqRel);
            }
            if let IntegrityCheck::Tampered { reason } = integrity {
                proc.stop_and_kill(true, None).await;
                self.remove_if_same(plugin_id, &proc).await;
                self.invalidate_cached_tools(plugin_id).await;
                items.push(HealthCheckItem {
                    subsystem: format!("plugin:{plugin_id}"),
                    status: HealthCheckStatus::Error,
                    error_code: Some("PLG-010".to_string()),
                    message: reason,
                });
                continue;
            }
            if recomputed {
                proc.update_entry_stamp(new_stamp);
            }

            items.push(HealthCheckItem {
                subsystem: format!("plugin:{plugin_id}"),
                status: HealthCheckStatus::Ok,
                error_code: None,
                message: format!("Plugin '{plugin_id}' running and verified"),
            });
        }
        Ok(items)
    }
}

#[async_trait]
impl HealthProbe for McpStdioPluginHost {
    fn name(&self) -> &'static str {
        "plugins"
    }

    async fn check(&self) -> AppResult<String> {
        let ids: Vec<String> = {
            let guard = self.processes.read().await;
            guard.keys().cloned().collect()
        };
        if ids.is_empty() {
            return Ok("0 active plugins".to_string());
        }
        let report = self.health_check_plugins(&ids).await?;
        if let Some(failed) = report
            .iter()
            .find(|item| item.status == HealthCheckStatus::Error)
        {
            let code = match failed.error_code.as_deref() {
                Some(c) => c,
                None => "PLG-004",
            };
            return Err(AppError::coded(
                code,
                ErrorClass::Transient,
                failed.message.clone(),
            ));
        }
        Ok(format!("{} active plugin(s) healthy", report.len()))
    }
}

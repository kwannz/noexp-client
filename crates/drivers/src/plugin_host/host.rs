//! Out-of-process MCP stdio plugin host (Section 6.9 / M15).
//!
//! Enforces:
//! - Lazy start on first tool call & resident reuse (no startup spawn)
//! - 10-minute idle process reclamation (configurable for tests)
//! - 1 automatic crash restart on the next call; explicit error if restart fails
//! - Strict `env_clear()` + baseline `PATH`/`HOME` + `manifest.env_allowlist`
//! - Manifest & entry-file SHA-256 tamper detection (`PLG-010`)
//! - Crash isolation (`PLG-004`, dead-process cleanup, `kill_on_drop(true)`)
//! - Untrusted tool description sanitization & truncation (Section 6.4 L400)

use std::collections::{HashMap, HashSet};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::io::BufReader;
use tokio::process::Command;
use tokio::sync::{watch, Mutex, RwLock};

use kernel::{
    AppError, AppResult, ErrorClass, HealthCheckItem, HealthCheckStatus, HealthProbe, PluginHost,
    PluginManifest, PluginRecord, PluginStatus, PluginToolInfo,
};

use super::hash::{
    sanitize_plugin_tool_description, stamp_manifest_hashes, verify_manifest_integrity,
    IntegrityCheck,
};
pub use super::process::{baseline_env_keys_for_platform, build_plugin_env};
use super::process::{lock_instant, touch_instant, RunningPlugin};

pub const DEFAULT_PLUGIN_RPC_TIMEOUT_MS: u64 = 10_000;
pub const DEFAULT_PLUGIN_IDLE_TIMEOUT_SECS: u64 = 600;
const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Debug, Default)]
struct CrashLifecycleState {
    crashed_plugins: HashSet<String>,
    restart_exhausted: HashSet<String>,
}

/// Production out-of-process MCP stdio plugin host implementing `kernel::PluginHost` & `HealthProbe`.
#[derive(Clone)]
pub struct McpStdioPluginHost {
    processes: Arc<RwLock<HashMap<String, Arc<Mutex<RunningPlugin>>>>>,
    start_locks: Arc<RwLock<HashMap<String, Arc<Mutex<()>>>>>,
    crash_state: Arc<StdMutex<CrashLifecycleState>>,
    next_instance_id: Arc<AtomicU64>,
    rpc_timeout: Duration,
    idle_timeout: Duration,
    env_overrides: Arc<HashMap<String, String>>,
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
            start_locks: Arc::new(RwLock::new(HashMap::new())),
            crash_state: Arc::new(StdMutex::new(CrashLifecycleState::default())),
            next_instance_id: Arc::new(AtomicU64::new(1)),
            rpc_timeout: Duration::from_millis(DEFAULT_PLUGIN_RPC_TIMEOUT_MS),
            idle_timeout: Duration::from_secs(DEFAULT_PLUGIN_IDLE_TIMEOUT_SECS),
            env_overrides: Arc::new(HashMap::new()),
        }
    }

    // integration-test-hook: configures idle reclamation window in real-process M15 integration tests
    pub fn with_idle_timeout(mut self, timeout: Duration) -> Self {
        self.idle_timeout = timeout.max(Duration::from_millis(50));
        self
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
        let handle = {
            let guard = self.processes.read().await;
            guard.get(plugin_id).cloned()
        }?;
        let proc = handle.lock().await;
        proc.pid
    }

    fn lock_crash_state(&self) -> std::sync::MutexGuard<'_, CrashLifecycleState> {
        match self.crash_state.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn mark_crashed(&self, plugin_id: &str) {
        let mut state = self.lock_crash_state();
        state.crashed_plugins.insert(plugin_id.to_string());
    }

    fn clear_crash_flags(&self, plugin_id: &str) {
        let mut state = self.lock_crash_state();
        state.crashed_plugins.remove(plugin_id);
        state.restart_exhausted.remove(plugin_id);
    }

    fn is_crashed(&self, plugin_id: &str) -> bool {
        let state = self.lock_crash_state();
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
                        let Some(handle) = candidate else {
                            break;
                        };
                        let mut proc = handle.lock().await;
                        if proc.instance_id != instance_id {
                            break;
                        }
                        if in_flight.load(Ordering::Acquire) > 0 {
                            drop(proc);
                            continue;
                        }
                        if lock_instant(&last_activity).elapsed() < idle_timeout {
                            drop(proc);
                            continue;
                        }
                        tracing::info!(
                            module = "PLG",
                            plugin_id = %plugin_id,
                            idle_secs = idle_timeout.as_secs(),
                            "Reclaiming idle MCP stdio plugin process"
                        );
                        proc.kill_best_effort().await;
                        drop(proc);
                        let mut write_guard = processes.write().await;
                        let matches_instance = match write_guard.get(&plugin_id) {
                            Some(cur) => Arc::ptr_eq(cur, &handle),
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

    async fn install_running_plugin(&self, proc: RunningPlugin) -> Arc<Mutex<RunningPlugin>> {
        let plugin_id = proc.manifest.id.clone();
        let instance_id = proc.instance_id;
        let last_activity = Arc::clone(&proc.last_activity);
        let in_flight = Arc::clone(&proc.in_flight);
        let shutdown_rx = proc.shutdown_tx.subscribe();
        let handle = Arc::new(Mutex::new(proc));

        {
            let mut guard = self.processes.write().await;
            guard.insert(plugin_id.clone(), Arc::clone(&handle));
        }
        self.spawn_idle_watchdog(plugin_id, instance_id, last_activity, in_flight, shutdown_rx);
        handle
    }

    async fn ensure_running_for_call(
        &self,
        manifest: &PluginManifest,
    ) -> AppResult<(Arc<Mutex<RunningPlugin>>, bool)> {
        let plugin_id = manifest.id.trim();
        if let Some(existing) = {
            let guard = self.processes.read().await;
            guard.get(plugin_id).cloned()
        } {
            let mut proc = existing.lock().await;
            if proc.has_exited().is_none() {
                drop(proc);
                return Ok((existing, false));
            }
            proc.kill_best_effort().await;
            drop(proc);
            self.remove_if_same(plugin_id, &existing).await;
            self.mark_crashed(plugin_id);
        }

        let start_lock = self.get_start_lock(plugin_id).await;
        let _start_guard = start_lock.lock().await;

        if let Some(existing) = {
            let guard = self.processes.read().await;
            guard.get(plugin_id).cloned()
        } {
            let mut proc = existing.lock().await;
            if proc.has_exited().is_none() {
                drop(proc);
                return Ok((existing, false));
            }
            proc.kill_best_effort().await;
            drop(proc);
            self.remove_if_same(plugin_id, &existing).await;
            self.mark_crashed(plugin_id);
        }

        let (was_crashed, exhausted) = {
            let state = self.lock_crash_state();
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
            Ok((proc, _tools)) => {
                let handle = self.install_running_plugin(proc).await;
                Ok((handle, was_crashed))
            }
            Err(err) => {
                if was_crashed {
                    let mut state = self.lock_crash_state();
                    state.restart_exhausted.insert(plugin_id.to_string());
                }
                Err(err)
            }
        }
    }

    async fn remove_if_same(&self, plugin_id: &str, expected: &Arc<Mutex<RunningPlugin>>) {
        let mut guard = self.processes.write().await;
        let is_same = match guard.get(plugin_id) {
            Some(cur) => Arc::ptr_eq(cur, expected),
            None => false,
        };
        if is_same {
            guard.remove(plugin_id);
        }
    }

    pub async fn verify_and_enforce_record(&self, record: &mut PluginRecord) -> AppResult<bool> {
        match verify_manifest_integrity(&record.manifest)? {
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
    ) -> AppResult<(RunningPlugin, Vec<PluginToolInfo>)> {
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
        if effective_manifest.manifest_hash.trim().is_empty()
            || effective_manifest.entry_hash.trim().is_empty()
        {
            stamp_manifest_hashes(&mut effective_manifest)?;
        } else if let IntegrityCheck::Tampered { reason } =
            verify_manifest_integrity(&effective_manifest)?
        {
            return Err(AppError::coded("PLG-010", ErrorClass::UserFixable, reason));
        }

        let mut cmd = Command::new(command_bin);
        cmd.args(&effective_manifest.args)
            .env_clear()
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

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

        let (shutdown_tx, _shutdown_rx) = watch::channel(false);
        let instance_id = self.next_instance_id.fetch_add(1, Ordering::Relaxed);
        let mut proc = RunningPlugin {
            instance_id,
            manifest: effective_manifest,
            child,
            stdin,
            stdout: BufReader::new(stdout),
            next_rpc_id: 1,
            last_activity: Arc::new(StdMutex::new(Instant::now())),
            in_flight: Arc::new(AtomicUsize::new(0)),
            shutdown_tx,
            pid,
        };

        let init_params = json!({
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "noexp", "version": "0.1.0" },
        });
        if let Err(err) = proc
            .send_request("initialize", init_params, self.rpc_timeout)
            .await
        {
            proc.kill_best_effort().await;
            return Err(err);
        }

        if let Err(err) = proc
            .send_notification("notifications/initialized", json!({}))
            .await
        {
            proc.kill_best_effort().await;
            return Err(err);
        }

        let list_result = match proc
            .send_request("tools/list", json!({}), self.rpc_timeout)
            .await
        {
            Ok(val) => val,
            Err(err) => {
                proc.kill_best_effort().await;
                return Err(err);
            }
        };

        let raw_tools = match list_result.get("tools").and_then(Value::as_array) {
            Some(arr) => arr.clone(),
            None => Vec::new(),
        };

        let mut tools = Vec::with_capacity(raw_tools.len());
        for raw in raw_tools {
            let Some(name) = raw
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let raw_desc = match raw.get("description").and_then(Value::as_str) {
                Some(desc) => desc,
                None => "Plugin-provided MCP tool",
            };
            let safe_desc = sanitize_plugin_tool_description(raw_desc);
            let input_schema = match raw
                .get("inputSchema")
                .or_else(|| raw.get("input_schema"))
                .cloned()
                .filter(|v| v.is_object())
            {
                Some(schema) => schema,
                None => json!({ "type": "object", "properties": {} }),
            };

            tools.push(PluginToolInfo {
                plugin_id: plugin_id.to_string(),
                name: name.to_string(),
                description: safe_desc,
                input_schema,
                auto_approve: false,
            });
        }

        touch_instant(&proc.last_activity);
        Ok((proc, tools))
    }

    async fn remove_dead_entry(&self, plugin_id: &str) {
        let mut guard = self.processes.write().await;
        guard.remove(plugin_id);
    }

    async fn execute_on_handle(
        &self,
        plugin_id: &str,
        handle: &Arc<Mutex<RunningPlugin>>,
        tool_name: &str,
        args: Value,
        timeout: Duration,
        was_crash_restart: bool,
    ) -> AppResult<Value> {
        let mut proc = handle.lock().await;
        proc.in_flight.fetch_add(1, Ordering::AcqRel);
        touch_instant(&proc.last_activity);

        match verify_manifest_integrity(&proc.manifest) {
            Ok(IntegrityCheck::Tampered { reason }) => {
                proc.in_flight.fetch_sub(1, Ordering::AcqRel);
                proc.kill_best_effort().await;
                drop(proc);
                self.remove_if_same(plugin_id, handle).await;
                return Err(AppError::coded("PLG-010", ErrorClass::UserFixable, reason));
            }
            Err(err) => {
                proc.in_flight.fetch_sub(1, Ordering::AcqRel);
                return Err(err);
            }
            Ok(IntegrityCheck::Valid) => {}
        }

        let params = json!({
            "name": tool_name,
            "arguments": args,
        });
        let result = proc.send_request("tools/call", params, timeout).await;
        proc.in_flight.fetch_sub(1, Ordering::AcqRel);
        touch_instant(&proc.last_activity);

        match result {
            Ok(val) => {
                self.clear_crash_flags(plugin_id);
                Ok(val)
            }
            Err(err) => {
                let crashed = err.code() == "PLG-004" || proc.has_exited().is_some();
                if crashed {
                    proc.kill_best_effort().await;
                    drop(proc);
                    self.remove_if_same(plugin_id, handle).await;
                    self.mark_crashed(plugin_id);
                    if was_crash_restart {
                        let mut state = self.lock_crash_state();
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
        self.clear_crash_flags(&manifest.id);

        let (proc, tools) = self.spawn_and_handshake(manifest).await?;
        let plugin_id = proc.manifest.id.clone();

        tracing::info!(
            module = "PLG",
            code = "PLG-000",
            plugin_id = %plugin_id,
            tool_count = tools.len(),
            "Started MCP stdio plugin and discovered tools"
        );

        let _handle = self.install_running_plugin(proc).await;
        Ok(tools)
    }

    async fn stop_plugin(&self, plugin_id: &str) -> AppResult<()> {
        self.clear_crash_flags(plugin_id);
        let removed = {
            let mut guard = self.processes.write().await;
            guard.remove(plugin_id)
        };
        if let Some(handle) = removed {
            let mut proc = handle.lock().await;
            proc.kill_best_effort().await;
        }
        Ok(())
    }

    async fn call_tool(&self, plugin_id: &str, tool_name: &str, args: Value) -> AppResult<Value> {
        let handle = {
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

        self.execute_on_handle(plugin_id, &handle, tool_name, args, self.rpc_timeout, false)
            .await
    }

    async fn call_tool_with_options(
        &self,
        manifest: &PluginManifest,
        tool_name: &str,
        args: Value,
        timeout: Option<Duration>,
        _cancel_rx: Option<watch::Receiver<bool>>,
    ) -> AppResult<Value> {
        let effective_timeout = match timeout {
            Some(dur) => dur,
            None => self.rpc_timeout,
        };
        let (handle, was_crash_restart) = self.ensure_running_for_call(manifest).await?;
        self.execute_on_handle(
            manifest.id.trim(),
            &handle,
            tool_name,
            args,
            effective_timeout,
            was_crash_restart,
        )
        .await
    }

    async fn is_running(&self, plugin_id: &str) -> bool {
        let handle = {
            let guard = self.processes.read().await;
            guard.get(plugin_id).cloned()
        };
        let Some(handle) = handle else {
            return false;
        };

        let mut proc = handle.lock().await;
        if proc.has_exited().is_some() {
            drop(proc);
            self.remove_dead_entry(plugin_id).await;
            self.mark_crashed(plugin_id);
            return false;
        }
        true
    }

    async fn health_check_plugins(&self, enabled_ids: &[String]) -> AppResult<Vec<HealthCheckItem>> {
        let mut items = Vec::with_capacity(enabled_ids.len());
        for plugin_id in enabled_ids {
            let handle = {
                let guard = self.processes.read().await;
                guard.get(plugin_id).cloned()
            };
            let Some(handle) = handle else {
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

            let mut proc = handle.lock().await;
            if let Some(exit_reason) = proc.has_exited() {
                drop(proc);
                self.remove_dead_entry(plugin_id).await;
                self.mark_crashed(plugin_id);
                items.push(HealthCheckItem {
                    subsystem: format!("plugin:{plugin_id}"),
                    status: HealthCheckStatus::Error,
                    error_code: Some("PLG-004".to_string()),
                    message: format!("Plugin '{plugin_id}' process crashed ({exit_reason})"),
                });
                continue;
            }

            if let IntegrityCheck::Tampered { reason } = verify_manifest_integrity(&proc.manifest)? {
                proc.kill_best_effort().await;
                drop(proc);
                self.remove_dead_entry(plugin_id).await;
                items.push(HealthCheckItem {
                    subsystem: format!("plugin:{plugin_id}"),
                    status: HealthCheckStatus::Error,
                    error_code: Some("PLG-010".to_string()),
                    message: reason,
                });
                continue;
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

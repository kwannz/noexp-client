//! Out-of-process MCP stdio plugin host (Section 6.9).
//!
//! Speaks newline-delimited JSON-RPC 2.0 over stdin/stdout (`initialize`,
//! `notifications/initialized`, `tools/list`, `tools/call`). Enforces:
//! - Strict `env_clear()` + baseline `PATH`/`HOME` + `manifest.env_allowlist`
//! - Manifest & entry-file SHA-256 tamper detection (`PLG-010`)
//! - Crash isolation (`PLG-004`, dead-process cleanup, `kill_on_drop(true)`)
//! - Untrusted tool description sanitization & truncation (Section 6.4 L400)

use std::collections::{HashMap, HashSet};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::{Mutex, RwLock};

use kernel::{
    AppError, AppResult, ErrorClass, HealthCheckItem, HealthCheckStatus, HealthProbe, PluginHost,
    PluginManifest, PluginRecord, PluginStatus, PluginToolInfo,
};

use super::hash::{
    sanitize_plugin_tool_description, stamp_manifest_hashes, verify_manifest_integrity,
    IntegrityCheck,
};

pub const DEFAULT_PLUGIN_RPC_TIMEOUT_MS: u64 = 10_000;
const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

struct RunningPlugin {
    manifest: PluginManifest,
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_rpc_id: u64,
    #[cfg_attr(not(test), allow(dead_code))]
    pid: Option<u32>,
}

impl RunningPlugin {
    fn has_exited(&mut self) -> Option<String> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(format!("exited with {status}")),
            Ok(None) => None,
            Err(err) => Some(format!("process wait failed: {err}")),
        }
    }

    async fn kill_best_effort(&mut self) {
        if let Err(err) = self.child.kill().await {
            tracing::debug!(
                module = "PLG",
                plugin_id = %self.manifest.id,
                error = %err,
                "Best-effort plugin child kill returned error (may already have exited)"
            );
        }
    }

    async fn send_json_line(&mut self, payload: &Value) -> AppResult<()> {
        let mut serialized = serde_json::to_string(payload).map_err(|err| {
            AppError::coded(
                "PLG-005",
                ErrorClass::Bug,
                format!("Failed to serialize MCP JSON-RPC payload: {err}"),
            )
        })?;
        serialized.push('\n');
        self.stdin
            .write_all(serialized.as_bytes())
            .await
            .map_err(|err| {
                AppError::coded(
                    "PLG-004",
                    ErrorClass::Transient,
                    format!(
                        "Plugin '{}' stdin write failed (process crashed or closed pipe): {err}",
                        self.manifest.id
                    ),
                )
            })?;
        self.stdin.flush().await.map_err(|err| {
            AppError::coded(
                "PLG-004",
                ErrorClass::Transient,
                format!(
                    "Plugin '{}' stdin flush failed (process crashed or closed pipe): {err}",
                    self.manifest.id
                ),
            )
        })
    }

    async fn send_notification(&mut self, method: &str, params: Value) -> AppResult<()> {
        let msg = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        self.send_json_line(&msg).await
    }

    async fn send_request(
        &mut self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> AppResult<Value> {
        if let Some(exit_reason) = self.has_exited() {
            return Err(AppError::coded(
                "PLG-004",
                ErrorClass::Transient,
                format!(
                    "Plugin '{}' process is no longer running ({exit_reason})",
                    self.manifest.id
                ),
            ));
        }

        let rpc_id = self.next_rpc_id;
        self.next_rpc_id = self.next_rpc_id.saturating_add(1);
        let req = json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "method": method,
            "params": params,
        });
        self.send_json_line(&req).await?;

        let read_fut = async {
            let mut line = String::new();
            loop {
                line.clear();
                let bytes = self.stdout.read_line(&mut line).await.map_err(|err| {
                    AppError::coded(
                        "PLG-004",
                        ErrorClass::Transient,
                        format!("Plugin '{}' stdout read failed: {err}", self.manifest.id),
                    )
                })?;
                if bytes == 0 {
                    let exit_detail = self
                        .has_exited()
                        .unwrap_or_else(|| "closed stdout unexpectedly".to_string());
                    return Err(AppError::coded(
                        "PLG-004",
                        ErrorClass::Transient,
                        format!("Plugin '{}' terminated ({exit_detail})", self.manifest.id),
                    ));
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let parsed: Value = serde_json::from_str(trimmed).map_err(|err| {
                    AppError::coded(
                        "PLG-005",
                        ErrorClass::UserFixable,
                        format!(
                            "Plugin '{}' emitted invalid JSON-RPC frame: {err}",
                            self.manifest.id
                        ),
                    )
                })?;

                // Ignore asynchronous server notifications without matching `id`.
                if parsed.get("id").and_then(Value::as_u64) != Some(rpc_id) {
                    continue;
                }
                if let Some(err_obj) = parsed.get("error") {
                    let message = err_obj
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown MCP error");
                    return Err(AppError::coded(
                        "PLG-006",
                        ErrorClass::UserFixable,
                        format!("Plugin '{}' RPC '{method}' error: {message}", self.manifest.id),
                    ));
                }
                return Ok(parsed.get("result").cloned().unwrap_or(Value::Null));
            }
        };

        tokio::time::timeout(timeout, read_fut)
            .await
            .map_err(|_| {
                AppError::coded(
                    "PLG-007",
                    ErrorClass::Transient,
                    format!(
                        "Plugin '{}' timed out after {}ms on MCP '{method}'",
                        self.manifest.id,
                        timeout.as_millis()
                    ),
                )
            })?
    }
}

/// Returns baseline environment variable names preserved after `env_clear()` per platform.
/// Windows requires `PATHEXT`, `TEMP`, `TMP`, `APPDATA`, and `LOCALAPPDATA` alongside
/// `PATH`, `HOME`, `USERPROFILE`, `SYSTEMROOT`, and `COMSPEC` so Node/Python/CLI plugins start cleanly.
pub const fn baseline_env_keys_for_platform(is_windows: bool) -> &'static [&'static str] {
    if is_windows {
        &[
            "PATH",
            "HOME",
            "USERPROFILE",
            "SYSTEMROOT",
            "COMSPEC",
            "PATHEXT",
            "TEMP",
            "TMP",
            "APPDATA",
            "LOCALAPPDATA",
        ]
    } else {
        &["PATH", "HOME"]
    }
}

/// Builds the strictly allowlisted environment map for a plugin child process (Section 6.9 #3).
/// Always starts from `env_clear()`, forwarding only baseline OS vars and the exact variable
/// names declared in `manifest.env_allowlist`.
pub fn build_plugin_env(
    manifest: &PluginManifest,
    env_overrides: &HashMap<String, String>,
) -> Vec<(String, String)> {
    let mut allowed_keys: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    let baseline = baseline_env_keys_for_platform(cfg!(windows));

    for key in baseline {
        let owned = (*key).to_string();
        if seen.insert(owned.clone()) {
            allowed_keys.push(owned);
        }
    }
    for key in &manifest.env_allowlist {
        let trimmed = key.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            allowed_keys.push(trimmed.to_string());
        }
    }

    let mut pairs = Vec::new();
    for key in allowed_keys {
        if let Some(val) = env_overrides.get(&key) {
            pairs.push((key, val.clone()));
        } else if let Ok(val) = std::env::var(&key) {
            pairs.push((key, val));
        }
    }
    pairs
}

/// Production out-of-process MCP stdio plugin host implementing `kernel::PluginHost` & `HealthProbe`.
#[derive(Clone)]
pub struct McpStdioPluginHost {
    processes: Arc<RwLock<HashMap<String, Arc<Mutex<RunningPlugin>>>>>,
    rpc_timeout: Duration,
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
            rpc_timeout: Duration::from_millis(DEFAULT_PLUGIN_RPC_TIMEOUT_MS),
            env_overrides: Arc::new(HashMap::new()),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_timeout(mut self, timeout: Duration) -> Self {
        self.rpc_timeout = timeout.max(Duration::from_millis(200));
        self
    }

    /// Provides deterministic environment values for allowlist testing without mutating global env.
    #[cfg(test)]
    pub(crate) fn with_env_overrides(mut self, overrides: HashMap<String, String>) -> Self {
        self.env_overrides = Arc::new(overrides);
        self
    }

    /// Returns the OS PID of a currently tracked running plugin subprocess, if available.
    #[cfg(test)]
    pub(crate) async fn process_pid(&self, plugin_id: &str) -> Option<u32> {
        let handle = {
            let guard = self.processes.read().await;
            guard.get(plugin_id).cloned()
        }?;
        let proc = handle.lock().await;
        proc.pid
    }

    /// Checks a persisted `PluginRecord` against current manifest & entry file hashes.
    /// When tampering is detected (Section 6.9 #2/#4):
    /// 1. Immediately stops any running subprocess for that plugin;
    /// 2. Transitions `record.status` to `PluginStatus::Tampered`;
    /// 3. Clears EVERY tool's `auto_approve = false`;
    /// 4. Records the exact tamper reason in `record.last_error`.
    ///
    /// Returns `Ok(true)` if tampering was detected and enforced, `Ok(false)` if valid.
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

        // Verify or stamp hashes before launching the subprocess.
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

        let mut proc = RunningPlugin {
            manifest: effective_manifest,
            child,
            stdin,
            stdout: BufReader::new(stdout),
            next_rpc_id: 1,
            pid,
        };

        // 1. MCP `initialize`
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

        // 2. MCP `notifications/initialized`
        if let Err(err) = proc
            .send_notification("notifications/initialized", json!({}))
            .await
        {
            proc.kill_best_effort().await;
            return Err(err);
        }

        // 3. MCP `tools/list`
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

        let raw_tools = list_result
            .get("tools")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_else(Vec::new);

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
            let raw_desc = raw
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("Plugin-provided MCP tool");
            let safe_desc = sanitize_plugin_tool_description(raw_desc);
            let input_schema = raw
                .get("inputSchema")
                .or_else(|| raw.get("input_schema"))
                .cloned()
                .filter(|v| v.is_object())
                .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));

            tools.push(PluginToolInfo {
                plugin_id: plugin_id.to_string(),
                name: name.to_string(),
                description: safe_desc,
                input_schema,
                auto_approve: false,
            });
        }

        Ok((proc, tools))
    }

    async fn remove_dead_entry(&self, plugin_id: &str) {
        let mut guard = self.processes.write().await;
        guard.remove(plugin_id);
    }
}

#[async_trait]
impl PluginHost for McpStdioPluginHost {
    async fn start_and_discover(&self, manifest: &PluginManifest) -> AppResult<Vec<PluginToolInfo>> {
        // Stop any stale process for this plugin before spawning a fresh one.
        self.stop_plugin(&manifest.id).await?;

        let (proc, tools) = self.spawn_and_handshake(manifest).await?;
        let plugin_id = proc.manifest.id.clone();

        tracing::info!(
            module = "PLG",
            code = "PLG-000",
            plugin_id = %plugin_id,
            tool_count = tools.len(),
            "Started MCP stdio plugin and discovered tools"
        );

        let mut guard = self.processes.write().await;
        guard.insert(plugin_id, Arc::new(Mutex::new(proc)));
        Ok(tools)
    }

    async fn stop_plugin(&self, plugin_id: &str) -> AppResult<()> {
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

        let mut proc = handle.lock().await;

        // Pre-call integrity check: detect on-disk entry file replacement immediately (Section 6.9 #2).
        if let IntegrityCheck::Tampered { reason } = verify_manifest_integrity(&proc.manifest)? {
            proc.kill_best_effort().await;
            drop(proc);
            self.remove_dead_entry(plugin_id).await;
            return Err(AppError::coded("PLG-010", ErrorClass::UserFixable, reason));
        }

        let params = json!({
            "name": tool_name,
            "arguments": args,
        });
        match proc
            .send_request("tools/call", params, self.rpc_timeout)
            .await
        {
            Ok(result) => Ok(result),
            Err(err) => {
                let crashed = err.code() == "PLG-004" || proc.has_exited().is_some();
                if crashed {
                    proc.kill_best_effort().await;
                    drop(proc);
                    self.remove_dead_entry(plugin_id).await;
                }
                Err(err)
            }
        }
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
                items.push(HealthCheckItem {
                    subsystem: format!("plugin:{plugin_id}"),
                    status: HealthCheckStatus::Error,
                    error_code: Some("PLG-004".to_string()),
                    message: format!("Enabled plugin '{plugin_id}' process is not running"),
                });
                continue;
            };

            let mut proc = handle.lock().await;
            if let Some(exit_reason) = proc.has_exited() {
                drop(proc);
                self.remove_dead_entry(plugin_id).await;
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
            return Err(AppError::coded(
                failed.error_code.as_deref().unwrap_or("PLG-004"),
                ErrorClass::Transient,
                failed.message.clone(),
            ));
        }
        Ok(format!("{} active plugin(s) healthy", report.len()))
    }
}

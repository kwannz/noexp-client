//! Subprocess wrapper & strict environment allowlist for MCP stdio plugins (Section 6.9 / M15).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::watch;

use kernel::{AppError, AppResult, ErrorClass, PluginManifest};

pub(crate) struct RunningPlugin {
    pub(crate) instance_id: u64,
    pub(crate) manifest: PluginManifest,
    pub(crate) child: Child,
    pub(crate) stdin: ChildStdin,
    pub(crate) stdout: BufReader<ChildStdout>,
    pub(crate) next_rpc_id: u64,
    pub(crate) last_activity: Arc<StdMutex<Instant>>,
    pub(crate) in_flight: Arc<AtomicUsize>,
    pub(crate) shutdown_tx: watch::Sender<bool>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) pid: Option<u32>,
}

pub(crate) fn lock_instant(cell: &StdMutex<Instant>) -> std::sync::MutexGuard<'_, Instant> {
    match cell.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub(crate) fn touch_instant(cell: &StdMutex<Instant>) {
    let mut guard = lock_instant(cell);
    *guard = Instant::now();
}

impl RunningPlugin {
    pub(crate) fn has_exited(&mut self) -> Option<String> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(format!("exited with {status}")),
            Ok(None) => None,
            Err(err) => Some(format!("process wait failed: {err}")),
        }
    }

    pub(crate) async fn kill_best_effort(&mut self) {
        if let Err(err) = self.shutdown_tx.send(true) {
            tracing::debug!(
                module = "PLG",
                plugin_id = %self.manifest.id,
                error = %err,
                "Idle watchdog receiver already closed during plugin shutdown"
            );
        }
        if let Err(err) = self.child.kill().await {
            tracing::debug!(
                module = "PLG",
                plugin_id = %self.manifest.id,
                error = %err,
                "Best-effort plugin child kill returned error (may already have exited)"
            );
        }
    }

    pub(crate) async fn send_json_line(&mut self, payload: &Value) -> AppResult<()> {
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

    pub(crate) async fn send_notification(&mut self, method: &str, params: Value) -> AppResult<()> {
        let msg = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        self.send_json_line(&msg).await
    }

    pub(crate) async fn send_request(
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
                    let exit_detail = match self.has_exited() {
                        Some(detail) => detail,
                        None => "closed stdout unexpectedly".to_string(),
                    };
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

                if parsed.get("id").and_then(Value::as_u64) != Some(rpc_id) {
                    continue;
                }
                if let Some(err_obj) = parsed.get("error") {
                    let message = match err_obj.get("message").and_then(Value::as_str) {
                        Some(msg) => msg,
                        None => "unknown MCP error",
                    };
                    return Err(AppError::coded(
                        "PLG-006",
                        ErrorClass::UserFixable,
                        format!("Plugin '{}' RPC '{method}' error: {message}", self.manifest.id),
                    ));
                }
                let result_val = match parsed.get("result") {
                    Some(v) => v.clone(),
                    None => Value::Null,
                };
                return Ok(result_val);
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

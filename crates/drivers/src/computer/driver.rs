//! Production `ComputerDriver` backed by `vercel-labs/agent-desktop` (Apache-2.0 Rust CLI).
//!
//! Enforces:
//! - Sole process-spawn boundary inside `crates/drivers` (`kill_on_drop(true)` + timeout + cancel)
//! - Strict headless semantic execution by default (`--headed` only when explicitly requested)
//! - Incremental `treeDiff` caching across snapshots to minimize LLM token consumption
//! - Post-action verification detecting `suspected_noop` when AX reports success with 0 UI delta

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use serde_json::Value;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::{watch, Mutex, RwLock};

use crate::computer::protocol::{
    build_action_args, classify_cli_error, parse_envelope, parse_permissions_obj,
    snapshot_scope_key, CliEnvelope,
};
use crate::computer::tree_diff::{compute_tree_diff, extract_opened_surfaces, CachedSnapshot};
use kernel::{
    AppError, AppResult, ComputerActionRequest, ComputerActionResult, ComputerBounds,
    ComputerDriver, ComputerPermissions, ComputerScreenshotRequest, ComputerScreenshotResult,
    ComputerSnapshotRequest, ComputerSnapshotResult, ComputerStatus, ComputerWindowInfo,
    ErrorClass,
};

pub const ENV_AGENT_DESKTOP_BIN: &str = "AGENT_DESKTOP_BIN";
pub const DEFAULT_COMPUTER_TIMEOUT_MS: u64 = 15_000;
const MAX_CACHED_BASELINES: usize = 32;

/// Runtime configuration for `AgentDesktopDriver`.
#[derive(Debug, Clone)]
pub struct AgentDesktopConfig {
    pub binary_path: Option<PathBuf>,
    pub session_id: Option<String>,
    pub timeout_ms: u64,
    pub disable_auto_discovery: bool,
}

impl AgentDesktopConfig {
    /// Test-isolated configuration that never auto-discovers a host-installed `agent-desktop`.
    pub fn test_isolated() -> Self {
        Self {
            disable_auto_discovery: true,
            ..Self::default()
        }
    }
}

impl Default for AgentDesktopConfig {
    fn default() -> Self {
        Self {
            binary_path: None,
            session_id: None,
            timeout_ms: DEFAULT_COMPUTER_TIMEOUT_MS,
            disable_auto_discovery: false,
        }
    }
}

/// Ordered platform-aware candidate paths for `agent-desktop`.
pub fn candidate_agent_desktop_paths(
    is_windows: bool,
    home: Option<&OsStr>,
    path_var: Option<&OsStr>,
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let bin_names: &[&str] = if is_windows {
        &["agent-desktop.exe", "agent-desktop.cmd", "agent-desktop"]
    } else {
        &["agent-desktop"]
    };

    if let Some(h) = home.filter(|v| !v.is_empty()) {
        let local_bin = PathBuf::from(h).join(".local").join("bin");
        let cargo_bin = PathBuf::from(h).join(".cargo").join("bin");
        for dir in [local_bin, cargo_bin] {
            for name in bin_names {
                candidates.push(dir.join(name));
            }
        }
    }

    if let Some(pv) = path_var {
        for dir in std::env::split_paths(pv) {
            if dir.as_os_str().is_empty() {
                continue;
            }
            for name in bin_names {
                candidates.push(dir.join(name));
            }
        }
    }

    if !is_windows {
        candidates.push(PathBuf::from("/opt/homebrew/bin/agent-desktop"));
        candidates.push(PathBuf::from("/usr/local/bin/agent-desktop"));
    }

    candidates
}

/// Resolves the `agent-desktop` executable path while enforcing test-mode isolation.
pub fn resolve_agent_desktop_binary(config: &AgentDesktopConfig) -> AppResult<PathBuf> {
    if let Some(explicit) = &config.binary_path {
        if explicit.is_file() {
            return Ok(explicit.clone());
        }
        return Err(AppError::coded(
            "CMP-051",
            ErrorClass::UserFixable,
            format!(
                "Configured agent-desktop binary does not exist: {}",
                explicit.display()
            ),
        ));
    }

    if let Some(env_bin) = std::env::var_os(ENV_AGENT_DESKTOP_BIN) {
        let candidate = PathBuf::from(env_bin);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    let test_mode_env = matches!(std::env::var("NOEXP_TEST_MODE"), Ok(ref v) if v == "1");
    if config.disable_auto_discovery || cfg!(test) || test_mode_env {
        return Err(AppError::coded(
            "CMP-050",
            ErrorClass::UserFixable,
            "agent-desktop auto-discovery is disabled in test mode; set AGENT_DESKTOP_BIN explicitly",
        ));
    }

    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let path_var = std::env::var_os("PATH");
    for candidate in
        candidate_agent_desktop_paths(cfg!(windows), home.as_deref(), path_var.as_deref())
    {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    Err(AppError::coded(
        "CMP-052",
        ErrorClass::UserFixable,
        "agent-desktop binary not found (install via `brew install vercel-labs/tap/agent-desktop` or set AGENT_DESKTOP_BIN)",
    ))
}

/// Production `ComputerDriver` driving `agent-desktop` subprocesses.
#[derive(Clone)]
pub struct AgentDesktopDriver {
    config: AgentDesktopConfig,
    state_root: Option<PathBuf>,
    exec_lock: Arc<Mutex<()>>,
    next_call_id: Arc<AtomicU64>,
    active_cancels: Arc<RwLock<HashMap<u64, watch::Sender<bool>>>>,
    baselines: Arc<RwLock<HashMap<String, CachedSnapshot>>>,
}

impl Default for AgentDesktopDriver {
    fn default() -> Self {
        Self::new(AgentDesktopConfig::default())
    }
}

impl AgentDesktopDriver {
    pub fn new(config: AgentDesktopConfig) -> Self {
        Self {
            config,
            state_root: None,
            exec_lock: Arc::new(Mutex::new(())),
            next_call_id: Arc::new(AtomicU64::new(1)),
            active_cancels: Arc::new(RwLock::new(HashMap::new())),
            baselines: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn with_state_root(mut self, root: PathBuf) -> Self {
        self.state_root = Some(root);
        self
    }

    async fn run_cli(
        &self,
        args: &[String],
        stdin_payload: Option<&str>,
        timeout_override_ms: Option<u32>,
    ) -> AppResult<CliEnvelope> {
        let bin = resolve_agent_desktop_binary(&self.config)?;
        let timeout_ms = timeout_override_ms
            .map(u64::from)
            .unwrap_or(self.config.timeout_ms)
            .clamp(500, 120_000);

        let mut cmd = Command::new(&bin);
        if let Some(state_root) = &self.state_root {
            cmd.env("AGENT_DESKTOP_HOME", state_root);
        }
        cmd.kill_on_drop(true);
        if let Some(ref sid) = self.config.session_id {
            if !sid.trim().is_empty() {
                cmd.arg("--session").arg(sid.trim());
            }
        }
        cmd.args(args);
        cmd.stdin(if stdin_payload.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());

        let call_id = self.next_call_id.fetch_add(1, Ordering::Relaxed);
        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        {
            let mut active = self.active_cancels.write().await;
            active.insert(call_id, cancel_tx);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                self.active_cancels.write().await.remove(&call_id);
                return Err(AppError::coded(
                    "CMP-053",
                    ErrorClass::Transient,
                    format!("Failed to spawn agent-desktop ({}): {err}", bin.display()),
                ));
            }
        };

        let child_stdin = child.stdin.take();
        let owned_payload = stdin_payload.map(|s| s.as_bytes().to_vec());

        // Write stdin concurrently with `wait_with_output()` inside the timeout/cancel window
        // so large payloads (> pipe buffer) can never deadlock outside the timeout.
        let io_future = async move {
            let write_fut = async move {
                if let (Some(mut stdin), Some(bytes)) = (child_stdin, owned_payload) {
                    if let Err(err) = stdin.write_all(&bytes).await {
                        tracing::warn!(
                            code = "CMP-054",
                            error = %err,
                            "Failed writing stdin payload to agent-desktop"
                        );
                    }
                    drop(stdin);
                }
            };
            let (_, wait_res) = tokio::join!(write_fut, child.wait_with_output());
            wait_res
        };

        let output_res = tokio::select! {
            biased;
            _changed = cancel_rx.changed() => {
                // `child` has `kill_on_drop(true)`, so dropping `io_future` terminates it.
                Err(AppError::Cancelled("Computer action cancelled".to_string()))
            }
            timed = tokio::time::timeout(Duration::from_millis(timeout_ms), io_future) => {
                match timed {
                    Ok(Ok(out)) => Ok(out),
                    Ok(Err(err)) => Err(AppError::coded(
                        "CMP-056",
                        ErrorClass::Transient,
                        format!("Failed waiting for agent-desktop output: {err}"),
                    )),
                    Err(_) => Err(AppError::coded(
                        "CMP-057",
                        ErrorClass::Transient,
                        format!("agent-desktop command timed out after {timeout_ms}ms"),
                    )),
                }
            }
        };

        self.active_cancels.write().await.remove(&call_id);

        let output = output_res?;
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        parse_envelope(&stdout, &stderr)
    }

    async fn store_baseline(&self, key: String, snap: CachedSnapshot) {
        let mut cache = self.baselines.write().await;
        if cache.len() >= MAX_CACHED_BASELINES && !cache.contains_key(&key) {
            if let Some(first_key) = cache.keys().next().cloned() {
                cache.remove(&first_key);
            }
        }
        cache.insert(key, snap);
    }

    async fn capture_raw_snapshot(
        &self,
        req: &ComputerSnapshotRequest,
    ) -> AppResult<(String, String, Option<String>, String, bool, u32, Value)> {
        let mut args = vec!["snapshot".to_string()];
        let clean_root = req.root_ref.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let clean_wid = req.window_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let clean_app = req.app.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let clean_surf = req.surface.as_deref().map(str::trim).filter(|s| !s.is_empty());

        if let Some(root_ref) = clean_root {
            // `--root` already embeds its snapshot & owning window; omit --app/--window-id/--surface.
            args.push("--root".to_string());
            args.push(root_ref.to_string());
        } else {
            if let Some(wid) = clean_wid {
                // Prefer `--window-id` alone over `--app` to avoid AMBIGUOUS_TARGET on multi-instance apps.
                args.push("--window-id".to_string());
                args.push(wid.to_string());
            } else if let Some(app) = clean_app {
                args.push("--app".to_string());
                args.push(app.to_string());
            }
            if let Some(surf) = clean_surf {
                args.push("--surface".to_string());
                args.push(surf.to_string());
            }
        }
        if req.interactive_only {
            args.push("-i".to_string());
        }
        if req.compact {
            args.push("--compact".to_string());
        }
        if req.skeleton {
            args.push("--skeleton".to_string());
        }
        if let Some(depth) = req.max_depth {
            args.push("--max-depth".to_string());
            args.push(depth.clamp(1, 32).to_string());
        }
        if req.include_bounds {
            args.push("--include-bounds".to_string());
        }
        if let Some(tms) = req.timeout_ms {
            args.push("--timeout-ms".to_string());
            args.push(tms.clamp(500, 60_000).to_string());
        }

        let env = self.run_cli(&args, None, req.timeout_ms).await?;
        if !env.ok {
            let class = classify_cli_error(env.error_code.as_deref());
            let code = env
                .error_code
                .unwrap_or_else(|| "SNAPSHOT_FAILED".to_string());
            let msg = env
                .error_message
                .unwrap_or_else(|| "agent-desktop snapshot failed".to_string());
            return Err(AppError::coded(
                "CMP-062",
                class,
                format!("agent-desktop snapshot failed ({code}): {msg}"),
            ));
        }

        let snapshot_id = env
            .data
            .get("snapshot_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let app = env
            .data
            .get("app")
            .and_then(Value::as_str)
            .or(req.app.as_deref())
            .unwrap_or("")
            .to_string();
        let window_id = env
            .data
            .get("window")
            .and_then(|w| w.get("id"))
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .or_else(|| req.window_id.clone());
        let surface = req
            .surface
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "window".to_string());
        let complete = env
            .data
            .get("complete")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let ref_count = env
            .data
            .get("ref_count")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .min(u64::from(u32::MAX)) as u32;
        let tree = env.data.get("tree").cloned().unwrap_or(Value::Null);

        Ok((snapshot_id, app, window_id, surface, complete, ref_count, tree))
    }
}

#[async_trait]
impl ComputerDriver for AgentDesktopDriver {
    async fn is_available(&self) -> bool {
        resolve_agent_desktop_binary(&self.config).is_ok()
    }

    async fn status(&self) -> AppResult<ComputerStatus> {
        let bin = match resolve_agent_desktop_binary(&self.config) {
            Ok(p) => p,
            Err(err) => {
                return Ok(ComputerStatus {
                    available: false,
                    binary_path: None,
                    version: None,
                    platform: None,
                    permissions: ComputerPermissions::default(),
                    supported_surfaces: Vec::new(),
                    detail: Some(err.to_string()),
                });
            }
        };

        let env = self.run_cli(&["status".to_string()], None, Some(5_000)).await?;
        if !env.ok {
            return Ok(ComputerStatus {
                available: false,
                binary_path: Some(bin.display().to_string()),
                version: None,
                platform: None,
                permissions: ComputerPermissions::default(),
                supported_surfaces: Vec::new(),
                detail: env.error_message,
            });
        }

        let version = env
            .data
            .get("version")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let platform = env
            .data
            .get("platform")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let permissions = env
            .data
            .get("permissions")
            .map(parse_permissions_obj)
            .unwrap_or_else(ComputerPermissions::default);
        let supported_surfaces: Vec<String> = env
            .data
            .get("supported_surfaces")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_else(Vec::new);

        Ok(ComputerStatus {
            available: true,
            binary_path: Some(bin.display().to_string()),
            version,
            platform,
            permissions,
            supported_surfaces,
            detail: None,
        })
    }

    async fn list_windows(&self, app: Option<&str>) -> AppResult<Vec<ComputerWindowInfo>> {
        let mut args = vec!["list-windows".to_string()];
        if let Some(a) = app.filter(|v| !v.trim().is_empty()) {
            args.push("--app".to_string());
            args.push(a.trim().to_string());
        }
        let env = self.run_cli(&args, None, Some(8_000)).await?;
        if !env.ok {
            let class = classify_cli_error(env.error_code.as_deref());
            let code = env
                .error_code
                .unwrap_or_else(|| "LIST_WINDOWS_FAILED".to_string());
            let msg = env
                .error_message
                .unwrap_or_else(|| "unknown error".to_string());
            return Err(AppError::coded(
                "CMP-063",
                class,
                format!("agent-desktop list-windows failed ({code}): {msg}"),
            ));
        }

        let items = env.data.as_array().cloned().unwrap_or_else(Vec::new);
        let mut windows = Vec::with_capacity(items.len());
        for item in items {
            let bounds = item.get("bounds").and_then(|b| {
                Some(ComputerBounds {
                    x: b.get("x")?.as_f64()?,
                    y: b.get("y")?.as_f64()?,
                    width: b.get("width")?.as_f64()?,
                    height: b.get("height")?.as_f64()?,
                })
            });
            windows.push(ComputerWindowInfo {
                id: item
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                app_name: item
                    .get("app_name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                title: item
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                pid: item
                    .get("pid")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    .min(u64::from(u32::MAX)) as u32,
                visible: item.get("visible").and_then(Value::as_bool).unwrap_or(false),
                is_focused: item
                    .get("is_focused")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                accessible: item
                    .get("accessible")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                bounds,
            });
        }
        Ok(windows)
    }

    async fn snapshot(&self, req: &ComputerSnapshotRequest) -> AppResult<ComputerSnapshotResult> {
        let _guard = self.exec_lock.lock().await;
        let (snapshot_id, app, window_id, surface, complete, ref_count, tree) =
            self.capture_raw_snapshot(req).await?;

        let cache_key = snapshot_scope_key(
            if app.is_empty() {
                req.app.as_deref()
            } else {
                Some(app.as_str())
            },
            window_id.as_deref().or(req.window_id.as_deref()),
            Some(surface.as_str()),
            req.root_ref.as_deref(),
            req.interactive_only,
            req.compact,
            req.skeleton,
            req.max_depth,
        );

        let previous = {
            let cache = self.baselines.read().await;
            cache.get(&cache_key).cloned()
        };

        let (returned_tree, diff) = if req.diff_from_last {
            if let Some(prev) = previous {
                let computed =
                    compute_tree_diff(&prev.snapshot_id, &prev.tree, &snapshot_id, &tree);
                (None, Some(computed))
            } else {
                (Some(tree.clone()), None)
            }
        } else {
            let optional_diff = previous
                .map(|prev| compute_tree_diff(&prev.snapshot_id, &prev.tree, &snapshot_id, &tree));
            (Some(tree.clone()), optional_diff)
        };

        self.store_baseline(
            cache_key,
            CachedSnapshot {
                snapshot_id: snapshot_id.clone(),
                tree,
            },
        )
        .await;

        Ok(ComputerSnapshotResult {
            snapshot_id,
            app,
            window_id,
            surface,
            complete,
            ref_count,
            tree: returned_tree,
            diff,
            captured_at: Utc::now().to_rfc3339(),
        })
    }

    async fn execute_action(&self, req: &ComputerActionRequest) -> AppResult<ComputerActionResult> {
        let _guard = self.exec_lock.lock().await;
        let (args, stdin_payload) = build_action_args(req)?;

        let verify_scope = if req.verify_effect && req.action.supports_noop_verification() {
            let has_target = req
                .app
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
                || req
                    .window_id
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty());
            if has_target {
                let snap_req = ComputerSnapshotRequest {
                    app: req.app.clone(),
                    window_id: req.window_id.clone(),
                    window_title: req.window_title.clone(),
                    surface: Some("window".to_string()),
                    root_ref: None,
                    // Keep non-interactive statictext nodes (e.g. Calculator display, status labels)
                    // so valid UI updates never false-positive as suspected_noop when `-i` strips text.
                    interactive_only: false,
                    compact: true,
                    skeleton: false,
                    max_depth: Some(10),
                    include_bounds: false,
                    diff_from_last: false,
                    timeout_ms: Some(3_000),
                };
                let key = snapshot_scope_key(
                    snap_req.app.as_deref(),
                    snap_req.window_id.as_deref(),
                    Some("window"),
                    None,
                    snap_req.interactive_only,
                    snap_req.compact,
                    snap_req.skeleton,
                    snap_req.max_depth,
                );
                let cached = {
                    let cache = self.baselines.read().await;
                    cache.get(&key).cloned()
                };
                let pre = match cached {
                    Some(prev) => Some(prev),
                    None => match self.capture_raw_snapshot(&snap_req).await {
                        Ok((sid, _, _, _, _, _, tree)) => Some(CachedSnapshot {
                            snapshot_id: sid,
                            tree,
                        }),
                        Err(err) => {
                            tracing::debug!(
                                code = "CMP-064",
                                error = %err,
                                "Pre-action baseline snapshot unavailable; skipping noop diff"
                            );
                            None
                        }
                    },
                };
                pre.map(|baseline| (snap_req, key, baseline))
            } else {
                None
            }
        } else {
            None
        };

        let env = self
            .run_cli(&args, stdin_payload.as_deref(), req.timeout_ms)
            .await?;
        let opened_surfaces = extract_opened_surfaces(&env.data);

        let mut tree_diff = None;
        let mut suspected_noop = false;
        let mut noop_reason = None;

        if env.ok {
            if let Some((snap_req, key, pre)) = verify_scope {
                match self.capture_raw_snapshot(&snap_req).await {
                    Ok((post_sid, _, _, _, _, _, post_tree)) => {
                        let diff = compute_tree_diff(
                            &pre.snapshot_id,
                            &pre.tree,
                            &post_sid,
                            &post_tree,
                        );
                        self.store_baseline(
                            key,
                            CachedSnapshot {
                                snapshot_id: post_sid,
                                tree: post_tree,
                            },
                        )
                        .await;
                        let adapter_verified =
                            env.delivery.as_deref() == Some("delivered_verified");
                        if opened_surfaces.is_empty() && !diff.changed && !adapter_verified {
                            suspected_noop = true;
                            noop_reason = Some(format!(
                                "Action '{}' reported success via accessibility API, but post-action AX tree diff showed 0 changes ({}) and no opened surfaces. Verify element state, try a different target, or request explicit foreground (--headed) escalation if this app ignores semantic actions.",
                                req.action.action_name(),
                                diff.summary
                            ));
                        }
                        tree_diff = Some(diff);
                    }
                    Err(err) => {
                        tracing::debug!(
                            code = "CMP-065",
                            error = %err,
                            "Post-action verification snapshot failed (window may have closed or changed)"
                        );
                    }
                }
            }
        }

        let raw_data = if env.data.is_null() {
            None
        } else {
            Some(env.data)
        };

        Ok(ComputerActionResult {
            ok: env.ok,
            command: env.command,
            headed: req.headed,
            delivery: env.delivery,
            retry: env.retry,
            suspected_noop,
            noop_reason,
            tree_diff,
            opened_surfaces,
            raw_data,
            error_code: env.error_code,
            error_message: env.error_message,
            executed_at: Utc::now().to_rfc3339(),
        })
    }

    async fn screenshot(
        &self,
        req: &ComputerScreenshotRequest,
    ) -> AppResult<ComputerScreenshotResult> {
        let _guard = self.exec_lock.lock().await;
        let mut args = vec!["screenshot".to_string()];
        // Priority: --screen > --window-id (alone) > --app.
        // Passing both --app and --window-id triggers AMBIGUOUS_TARGET on multi-instance apps in agent-desktop 1.3.1.
        if let Some(screen) = req.screen {
            args.push("--screen".to_string());
            args.push(screen.to_string());
        } else if let Some(wid) = req.window_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--window-id".to_string());
            args.push(wid.to_string());
        } else if let Some(app) = req.app.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--app".to_string());
            args.push(app.to_string());
        }

        let env = self.run_cli(&args, None, Some(10_000)).await?;
        if !env.ok {
            return Err(AppError::coded(
                "CMP-066",
                ErrorClass::UserFixable,
                format!(
                    "agent-desktop screenshot failed ({}): {}",
                    env.error_code
                        .unwrap_or_else(|| "SCREENSHOT_FAILED".to_string()),
                    env.error_message
                        .unwrap_or_else(|| "unknown error".to_string())
                ),
            ));
        }

        let base64_png = env
            .data
            .as_str()
            .or_else(|| env.data.get("base64").and_then(Value::as_str))
            .or_else(|| env.data.get("data").and_then(Value::as_str))
            .or_else(|| env.data.get("png").and_then(Value::as_str))
            .or_else(|| env.data.get("image").and_then(Value::as_str))
            .ok_or_else(|| {
                AppError::coded(
                    "CMP-067",
                    ErrorClass::Bug,
                    "agent-desktop screenshot succeeded but returned no base64 PNG payload",
                )
            })?
            .to_string();

        let width = env
            .data
            .get("width")
            .and_then(Value::as_u64)
            .map(|n| n.min(u64::from(u32::MAX)) as u32);
        let height = env
            .data
            .get("height")
            .and_then(Value::as_u64)
            .map(|n| n.min(u64::from(u32::MAX)) as u32);
        let scale_factor = env
            .data
            .get("scale")
            .or_else(|| env.data.get("scale_factor"))
            .and_then(Value::as_f64);

        Ok(ComputerScreenshotResult {
            app: req.app.clone(),
            window_id: req.window_id.clone(),
            mime_type: "image/png".to_string(),
            width,
            height,
            scale_factor,
            base64_png,
            captured_at: Utc::now().to_rfc3339(),
        })
    }

    async fn cancel_active(&self) -> AppResult<bool> {
        let active = self.active_cancels.read().await;
        if active.is_empty() {
            return Ok(false);
        }
        for tx in active.values() {
            if let Err(err) = tx.send(true) {
                tracing::debug!(
                    code = "CMP-058",
                    error = %err,
                    "Active computer cancel receiver already dropped"
                );
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use kernel::ComputerAction;

    use super::*;

    #[test]
    fn test_mode_disables_auto_discovery_with_cmp_050() {
        let cfg = AgentDesktopConfig::test_isolated();
        let err = resolve_agent_desktop_binary(&cfg).expect_err("isolated config must fail closed");
        assert_eq!(err.code(), "CMP-050");
    }

    #[test]
    fn build_action_args_is_headless_by_default_and_never_passes_force_to_press() {
        let headless_req = ComputerActionRequest {
            action: ComputerAction::Click {
                target_ref: "@s1:e4".to_string(),
            },
            app: Some("Calculator".to_string()),
            window_id: None,
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        };
        let (args, stdin) = build_action_args(&headless_req).expect("args");
        assert!(!args.contains(&"--headed".to_string()));
        assert_eq!(args, vec!["click", "@s1:e4"]);
        assert!(stdin.is_none());

        let press_req = ComputerActionRequest {
            action: ComputerAction::PressKey {
                combo: "cmd+c".to_string(),
                app: Some("Notes".to_string()),
                window_id: None,
            },
            app: None,
            window_id: None,
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: true,
            timeout_ms: None,
        };
        let (press_args, _) = build_action_args(&press_req).expect("press");
        assert!(!press_args.contains(&"--force".to_string()));
        assert!(!press_args.contains(&"--headed".to_string()));

        let headed_req = ComputerActionRequest {
            action: ComputerAction::MouseClick {
                x: 120.4,
                y: 88.6,
                button: Some("left".to_string()),
                count: Some(1),
            },
            app: None,
            window_id: None,
            window_title: None,
            target_label: None,
            headed: true,
            verify_effect: false,
            timeout_ms: None,
        };
        let (headed_args, _) = build_action_args(&headed_req).expect("headed");
        assert_eq!(headed_args[0], "--headed");
        assert!(headed_args.contains(&"--xy=120,89".to_string()));

        // Hover supports --timeout-ms.
        let hover_req = ComputerActionRequest {
            action: ComputerAction::Hover {
                target_ref: "@s1:e2".to_string(),
            },
            app: None,
            window_id: None,
            window_title: None,
            target_label: None,
            headed: true,
            verify_effect: false,
            timeout_ms: Some(2500),
        };
        let (hover_args, _) = build_action_args(&hover_req).expect("hover");
        assert!(hover_args.contains(&"--timeout-ms".to_string()));

        // Reject leading-dash flag injection & empty refs & invalid mouse button.
        let bad_close = ComputerActionRequest {
            action: ComputerAction::CloseApp {
                app: "--force".to_string(),
                force: false,
            },
            app: None,
            window_id: None,
            window_title: None,
            target_label: None,
            headed: false,
            verify_effect: false,
            timeout_ms: None,
        };
        assert!(matches!(
            build_action_args(&bad_close),
            Err(AppError::InvalidInput(_))
        ));

        let bad_btn = ComputerActionRequest {
            action: ComputerAction::MouseClick {
                x: 1.0,
                y: 2.0,
                button: Some("side".to_string()),
                count: None,
            },
            app: None,
            window_id: None,
            window_title: None,
            target_label: None,
            headed: true,
            verify_effect: false,
            timeout_ms: None,
        };
        assert!(matches!(
            build_action_args(&bad_btn),
            Err(AppError::InvalidInput(_))
        ));
    }
}

//! 职责：基于持久化 `cua-driver mcp` 子进程实现生产级 `kernel::ComputerDriver`（`CUA-01..03`）。
//! 边界与依赖：位于 `crates/drivers/src/computer`，协同 `super::session`、`crate::process` 与 `crate::jsonrpc` 管理子进程与 MCP `2025-06-18` 会话。
//! 核心不变量/约束：单飞串行请求与单调 `stop_epoch` 全局急停屏障；默认后台投递（仅 `headed: true` 传 `"foreground"`）；仅 `initialize` 与只读工具允许崩溃自动重试一次，变更类动作至多执行一次；子进程重启即清空并限制窗口/快照缓存容量；畸形响应必报 `CMP-068`。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use serde_json::{json, Value};
use tokio::sync::{watch, Mutex, RwLock};

use crate::computer::actions::{
    action_element_token, build_cua_action_call, parse_cua_action_reply,
};
use crate::computer::image::bound_screenshot;
use crate::computer::protocol::{
    classify_cua_error, extract_refusal, malformed, parse_cua_permissions, parse_element_token,
    parse_health_report, parse_mcp_initialize_result, parse_mcp_tool_reply, parse_window_list,
    parse_window_snapshot, snapshot_scope_key, McpToolReply, ParsedWindowEntry,
    ParsedWindowSnapshot, MCP_PROTOCOL_VERSION,
};
use crate::computer::session::{
    cancelled_error, insert_bounded, map_jsonrpc_error, repeated_crash_error, wait_epoch_changed,
    ActiveCancelGuard, CuaMcpSession, PendingOpGuard, MAX_CACHED_BASELINES, MAX_CACHED_WINDOWS,
    MAX_SNAPSHOT_OWNERS,
};
pub use crate::computer::session::{
    resolve_cua_driver_binary, CuaDriverConfig, DEFAULT_COMPUTER_TIMEOUT_MS,
};
use crate::computer::tree_diff::{compute_tree_diff, extract_opened_surfaces, CachedSnapshot};
use crate::jsonrpc::{JsonRpcError, StdioJsonRpcSession};
use crate::process::ProcessSpec;
use kernel::{
    AppError, AppResult, ComputerAction, ComputerActionRequest, ComputerActionResult,
    ComputerDriver, ComputerPermissionState, ComputerPermissions, ComputerScreenshotRequest,
    ComputerScreenshotResult, ComputerSnapshotRequest, ComputerSnapshotResult, ComputerStatus,
    ComputerWindowInfo, CuaActionEffect, ErrorClass,
};

/// Production [`ComputerDriver`] driving a persistent `cua-driver mcp` subprocess over stdio JSON-RPC 2.0.
#[derive(Clone)]
pub struct CuaDriver {
    config: CuaDriverConfig,
    state_root: Option<PathBuf>,
    op_lock: Arc<Mutex<()>>,
    session: Arc<Mutex<Option<CuaMcpSession>>>,
    next_call_id: Arc<AtomicU64>,
    stop_epoch: Arc<AtomicU64>,
    stop_tx: Arc<watch::Sender<u64>>,
    pending_ops: Arc<AtomicU64>,
    active_cancels: Arc<StdMutex<HashMap<u64, watch::Sender<bool>>>>,
    window_cache: Arc<RwLock<HashMap<String, (u32, u64, String)>>>,
    snapshot_owners: Arc<RwLock<HashMap<String, (u32, u64, String)>>>,
    baselines: Arc<RwLock<HashMap<String, CachedSnapshot>>>,
}

impl Default for CuaDriver {
    fn default() -> Self {
        Self::new(CuaDriverConfig::default())
    }
}

impl CuaDriver {
    pub fn new(config: CuaDriverConfig) -> Self {
        let (stop_tx, _stop_rx) = watch::channel(0_u64);
        Self {
            config,
            state_root: None,
            op_lock: Arc::new(Mutex::new(())),
            session: Arc::new(Mutex::new(None)),
            next_call_id: Arc::new(AtomicU64::new(1)),
            stop_epoch: Arc::new(AtomicU64::new(0)),
            stop_tx: Arc::new(stop_tx),
            pending_ops: Arc::new(AtomicU64::new(0)),
            active_cancels: Arc::new(StdMutex::new(HashMap::new())),
            window_cache: Arc::new(RwLock::new(HashMap::new())),
            snapshot_owners: Arc::new(RwLock::new(HashMap::new())),
            baselines: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn with_state_root(mut self, root: PathBuf) -> Self {
        self.state_root = Some(root);
        self
    }

    fn check_epoch(&self, observed: u64) -> AppResult<()> {
        if self.stop_epoch.load(Ordering::SeqCst) != observed {
            return Err(cancelled_error());
        }
        Ok(())
    }

    async fn acquire_op(
        &self,
    ) -> AppResult<(u64, tokio::sync::MutexGuard<'_, ()>, PendingOpGuard<'_>)> {
        let observed = self.stop_epoch.load(Ordering::SeqCst);
        self.pending_ops.fetch_add(1, Ordering::SeqCst);
        let pending = PendingOpGuard {
            counter: &self.pending_ops,
        };
        let mut rx = self.stop_tx.subscribe();
        self.check_epoch(observed)?;
        let guard = tokio::select! {
            biased;
            () = wait_epoch_changed(&mut rx, observed) => return Err(cancelled_error()),
            guard = self.op_lock.lock() => guard,
        };
        self.check_epoch(observed)?;
        Ok((observed, guard, pending))
    }

    async fn clear_session_caches(&self) {
        self.window_cache.write().await.clear();
        self.snapshot_owners.write().await.clear();
    }

    async fn spawn_and_handshake(
        &self,
        bin: &Path,
        timeout: Duration,
        cancel_rx: &watch::Receiver<bool>,
    ) -> Result<CuaMcpSession, JsonRpcError> {
        let mut spec = ProcessSpec::new(bin).arg("mcp");
        if let Some(root) = &self.state_root {
            spec = spec.env("CUA_DRIVER_RS_HOME", root);
        }
        let mut rpc = StdioJsonRpcSession::spawn(spec)?;
        let init_res = rpc
            .request(
                "initialize",
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "noexp", "version": "0.1.0" },
                }),
                timeout,
                Some(cancel_rx.clone()),
            )
            .await?;
        let server_version = match parse_mcp_initialize_result(&init_res) {
            Ok(v) => v,
            Err(err) => {
                rpc.terminate().await;
                return Err(JsonRpcError::Framing {
                    detail: err.to_string(),
                });
            }
        };
        rpc.notify("notifications/initialized", None).await?;
        Ok(CuaMcpSession {
            rpc,
            binary_path: bin.to_path_buf(),
            server_version,
        })
    }

    async fn call_tool(
        &self,
        tool_name: &str,
        mut arguments: Value,
        timeout_override_ms: Option<u32>,
        observed_epoch: u64,
        retry_on_crash: bool,
    ) -> AppResult<(McpToolReply, Option<String>, PathBuf)> {
        self.check_epoch(observed_epoch)?;
        let bin = resolve_cua_driver_binary(&self.config)?;
        let timeout_ms = timeout_override_ms
            .map(u64::from)
            .unwrap_or(self.config.timeout_ms)
            .clamp(500, 120_000);
        let timeout = Duration::from_millis(timeout_ms);

        if let Some(sid) = self
            .config
            .session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Some(obj) = arguments.as_object_mut() {
                obj.entry("session".to_string())
                    .or_insert_with(|| Value::String(sid.to_string()));
            }
        }

        let call_id = self.next_call_id.fetch_add(1, Ordering::Relaxed);
        let (cancel_tx, cancel_rx) = watch::channel(false);
        {
            let mut active = self
                .active_cancels
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if self.stop_epoch.load(Ordering::SeqCst) != observed_epoch {
                return Err(cancelled_error());
            }
            active.insert(call_id, cancel_tx);
        }
        let _active_guard = ActiveCancelGuard {
            map: &self.active_cancels,
            call_id,
        };

        for attempt in 0..2 {
            if *cancel_rx.borrow() || self.stop_epoch.load(Ordering::SeqCst) != observed_epoch {
                return Err(cancelled_error());
            }
            let (existing, stale) = {
                let mut slot = self.session.lock().await;
                match slot.take() {
                    Some(mut s) => {
                        if s.binary_path == bin && s.rpc.is_alive() {
                            (Some(s), None)
                        } else {
                            (None, Some(s))
                        }
                    }
                    None => (None, None),
                }
            };
            if let Some(mut dead) = stale {
                dead.rpc.terminate().await;
                self.clear_session_caches().await;
            }

            let mut session = match existing {
                Some(s) => s,
                None => {
                    self.clear_session_caches().await;
                    match self.spawn_and_handshake(&bin, timeout, &cancel_rx).await {
                        Ok(s) => s,
                        Err(JsonRpcError::TransportClosed { stderr_tail }) if attempt == 0 => {
                            tracing::warn!(
                                code = "CMP-056",
                                tool = tool_name,
                                stderr = %stderr_tail,
                                "cua-driver mcp exited during initialize; restarting once"
                            );
                            continue;
                        }
                        Err(err) => return Err(map_jsonrpc_error(err, "initialize")),
                    }
                }
            };

            if *cancel_rx.borrow() || self.stop_epoch.load(Ordering::SeqCst) != observed_epoch {
                session.rpc.terminate().await;
                self.clear_session_caches().await;
                return Err(cancelled_error());
            }

            let rpc_res = session
                .rpc
                .request(
                    "tools/call",
                    json!({
                        "name": tool_name,
                        "arguments": arguments,
                    }),
                    timeout,
                    Some(cancel_rx.clone()),
                )
                .await;

            match rpc_res {
                Ok(raw_val) => {
                    let server_ver = session.server_version.clone();
                    *self.session.lock().await = Some(session);
                    let reply = parse_mcp_tool_reply(&raw_val)?;
                    return Ok((reply, server_ver, bin));
                }
                Err(JsonRpcError::TransportClosed { stderr_tail })
                    if retry_on_crash && attempt == 0 =>
                {
                    self.clear_session_caches().await;
                    tracing::warn!(
                        code = "CMP-056",
                        tool = tool_name,
                        stderr = %stderr_tail,
                        "cua-driver mcp crashed during read-only tools/call; restarting once"
                    );
                    continue;
                }
                Err(err) => {
                    if matches!(err, JsonRpcError::RemoteError { .. }) {
                        *self.session.lock().await = Some(session);
                    } else {
                        self.clear_session_caches().await;
                    }
                    return Err(map_jsonrpc_error(err, tool_name));
                }
            }
        }

        Err(repeated_crash_error(tool_name))
    }

    async fn fetch_windows_internal(
        &self,
        app: Option<&str>,
        epoch: u64,
    ) -> AppResult<Vec<ParsedWindowEntry>> {
        let mut args = json!({});
        let clean_app = app.map(str::trim).filter(|s| !s.is_empty());
        if let Some(a) = clean_app {
            args["app"] = Value::String(a.to_string());
        }
        let (reply, _, _) = self
            .call_tool("list_windows", args, Some(8_000), epoch, true)
            .await?;
        if reply.is_error {
            let (code, msg) = extract_refusal(&reply, "LIST_WINDOWS_FAILED")?;
            return Err(AppError::coded(
                "CMP-063",
                classify_cua_error(Some(&code)),
                format!("cua-driver list_windows failed ({code}): {msg}"),
            ));
        }
        let sc = reply
            .structured
            .as_ref()
            .ok_or_else(|| malformed("list_windows returned no structuredContent"))?;
        let parsed = parse_window_list(sc, clean_app.is_none())?;
        {
            let mut cache = self.window_cache.write().await;
            if clean_app.is_none() {
                cache.clear();
            }
            for entry in &parsed {
                insert_bounded(
                    &mut cache,
                    MAX_CACHED_WINDOWS,
                    entry.info.id.clone(),
                    (
                        entry.info.pid,
                        entry.window_id_num,
                        entry.info.app_name.clone(),
                    ),
                );
            }
        }
        Ok(parsed)
    }

    async fn resolve_window_target(
        &self,
        app: Option<&str>,
        window_id: Option<&str>,
        root_ref: Option<&str>,
        epoch: u64,
    ) -> AppResult<(u32, u64, String, String)> {
        if let Some(root) = root_ref.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some((sid, _)) = parse_element_token(root) {
                if let Some((pid, wid_num, app_name)) =
                    self.snapshot_owners.read().await.get(sid).cloned()
                {
                    return Ok((pid, wid_num, wid_num.to_string(), app_name));
                }
            }
        }
        let clean_wid = window_id.map(str::trim).filter(|s| !s.is_empty());
        let clean_app = app.map(str::trim).filter(|s| !s.is_empty());

        if let Some(wid) = clean_wid {
            if let Some((pid, wid_num, app_name)) = self.window_cache.read().await.get(wid).cloned()
            {
                return Ok((pid, wid_num, wid.to_string(), app_name));
            }
        }

        let entries = self.fetch_windows_internal(clean_app, epoch).await?;
        let chosen = if let Some(wid) = clean_wid {
            entries.into_iter().find(|e| e.info.id == wid)
        } else {
            let focused_idx = entries.iter().position(|e| e.info.is_focused);
            let visible_idx = entries.iter().position(|e| e.info.visible);
            let idx = focused_idx
                .or(visible_idx)
                .or((!entries.is_empty()).then_some(0));
            idx.and_then(|i| entries.into_iter().nth(i))
        };

        let Some(entry) = chosen else {
            return Err(AppError::coded(
                "CMP-062",
                ErrorClass::UserFixable,
                "Target desktop window not found in live window inventory".to_string(),
            ));
        };
        Ok((
            entry.info.pid,
            entry.window_id_num,
            entry.info.id,
            entry.info.app_name,
        ))
    }

    async fn store_baseline(&self, key: String, snap: CachedSnapshot) {
        let mut cache = self.baselines.write().await;
        insert_bounded(&mut cache, MAX_CACHED_BASELINES, key, snap);
    }

    async fn capture_raw_snapshot(
        &self,
        req: &ComputerSnapshotRequest,
        epoch: u64,
    ) -> AppResult<ParsedWindowSnapshot> {
        let (pid, wid_num, wid_str, resolved_app) = self
            .resolve_window_target(
                req.app.as_deref(),
                req.window_id.as_deref(),
                req.root_ref.as_deref(),
                epoch,
            )
            .await?;

        let mut args = json!({
            "pid": pid,
            "window_id": wid_num,
            "tree_format": "both",
            "include_screenshot": false,
        });
        if let Some(depth) = req.max_depth {
            args["max_depth"] = Value::from(depth.clamp(1, 32));
        }
        if let Some(tms) = req.timeout_ms {
            args["timeout_ms"] = Value::from(tms.clamp(500, 60_000));
        }

        let (reply, _, _) = self
            .call_tool("get_window_state", args, req.timeout_ms, epoch, true)
            .await?;
        if reply.is_error {
            let (code, msg) = extract_refusal(&reply, "SNAPSHOT_FAILED")?;
            return Err(AppError::coded(
                "CMP-062",
                classify_cua_error(Some(&code)),
                format!("cua-driver get_window_state failed ({code}): {msg}"),
            ));
        }
        let sc = reply
            .structured
            .as_ref()
            .ok_or_else(|| malformed("get_window_state returned no structuredContent"))?;
        let parsed = parse_window_snapshot(
            sc,
            Some(resolved_app.as_str()),
            Some(wid_str.as_str()),
            req.interactive_only,
            req.skeleton,
            req.max_depth,
            req.include_bounds,
        )?;
        let owner = (parsed.pid, parsed.window_id_num, parsed.app.clone());
        insert_bounded(
            &mut *self.snapshot_owners.write().await,
            MAX_SNAPSHOT_OWNERS,
            parsed.snapshot_id.clone(),
            owner.clone(),
        );
        insert_bounded(
            &mut *self.window_cache.write().await,
            MAX_CACHED_WINDOWS,
            parsed.window_id.clone(),
            owner,
        );
        Ok(parsed)
    }

    async fn resolve_action_target(
        &self,
        req: &ComputerActionRequest,
        epoch: u64,
    ) -> AppResult<Option<(u32, u64)>> {
        let action_wid = match &req.action {
            ComputerAction::PressKey { window_id, .. }
            | ComputerAction::FocusWindow { window_id, .. } => {
                window_id.as_deref().or(req.window_id.as_deref())
            }
            _ => req.window_id.as_deref(),
        }
        .map(str::trim)
        .filter(|s| !s.is_empty());

        let action_app = match &req.action {
            ComputerAction::PressKey { app, .. } | ComputerAction::FocusWindow { app, .. } => {
                app.as_deref().or(req.app.as_deref())
            }
            ComputerAction::CloseApp { app, .. } => Some(app.as_str()),
            ComputerAction::LaunchApp { .. } => return Ok(None),
            _ => req.app.as_deref(),
        }
        .map(str::trim)
        .filter(|s| !s.is_empty());

        if let Some(target_ref) = action_element_token(&req.action) {
            if let Some((sid, _)) = parse_element_token(target_ref) {
                if let Some((pid, wid_num)) = self
                    .snapshot_owners
                    .read()
                    .await
                    .get(sid)
                    .map(|&(p, w, _)| (p, w))
                {
                    return Ok(Some((pid, wid_num)));
                }
            }
            if let Some(wid) = action_wid {
                if let Some((pid, wid_num)) = self
                    .window_cache
                    .read()
                    .await
                    .get(wid)
                    .map(|&(p, w, _)| (p, w))
                {
                    return Ok(Some((pid, wid_num)));
                }
            }
            return Ok(None);
        }

        if action_wid.is_none() && action_app.is_none() {
            return Ok(None);
        }
        if let ComputerAction::CloseApp { app, .. } = &req.action {
            if app.trim().is_empty() || app.trim().starts_with('-') {
                return Err(AppError::InvalidInput(format!("Invalid app '{app}'")));
            }
        }
        let (pid, wid_num, _, _) = self
            .resolve_window_target(action_app, action_wid, None, epoch)
            .await?;
        Ok(Some((pid, wid_num)))
    }
}

#[async_trait]
impl ComputerDriver for CuaDriver {
    async fn is_available(&self) -> bool {
        resolve_cua_driver_binary(&self.config).is_ok()
    }

    async fn status(&self) -> AppResult<ComputerStatus> {
        let unavailable = |bin: Option<&Path>, ver: Option<String>, perms, detail| ComputerStatus {
            available: false,
            binary_path: bin.map(|p| p.display().to_string()),
            version: ver,
            platform: None,
            permissions: perms,
            supported_surfaces: Vec::new(),
            detail: Some(detail),
        };
        let bin = match resolve_cua_driver_binary(&self.config) {
            Ok(p) => p,
            Err(err) => {
                return Ok(unavailable(
                    None,
                    None,
                    ComputerPermissions::default(),
                    err.to_string(),
                ))
            }
        };

        let (epoch, _guard, _pending) = self.acquire_op().await?;
        let (perm_reply, init_ver, _) = self
            .call_tool(
                "check_permissions",
                json!({ "prompt": false }),
                Some(5_000),
                epoch,
                true,
            )
            .await?;
        if perm_reply.is_error {
            let (_, msg) = extract_refusal(&perm_reply, "PERM_DENIED")?;
            return Ok(unavailable(
                Some(&bin),
                init_ver,
                ComputerPermissions::default(),
                msg,
            ));
        }
        let perm_sc = perm_reply
            .structured
            .as_ref()
            .ok_or_else(|| malformed("check_permissions returned no structuredContent"))?;
        let permissions = parse_cua_permissions(perm_sc)?;

        let (health_reply, _, _) = self
            .call_tool("health_report", json!({}), Some(5_000), epoch, true)
            .await?;
        if health_reply.is_error {
            let (_, msg) = extract_refusal(&health_reply, "HEALTH_FAILED")?;
            return Ok(unavailable(Some(&bin), init_ver, permissions, msg));
        }
        let health_sc = health_reply
            .structured
            .as_ref()
            .ok_or_else(|| malformed("health_report returned no structuredContent"))?;
        let health = parse_health_report(health_sc)?;

        let ax_denied = permissions.accessibility == ComputerPermissionState::Denied;
        let available = !ax_denied && health.overall != "failed";
        let detail = (!available)
            .then(|| {
                health
                    .failure_detail
                    .or_else(|| ax_denied.then(|| "Accessibility permission is denied".to_string()))
            })
            .flatten();

        Ok(ComputerStatus {
            available,
            binary_path: Some(bin.display().to_string()),
            version: health.version.or(init_ver),
            platform: health.platform,
            permissions,
            supported_surfaces: if available {
                vec!["window".to_string(), "desktop".to_string()]
            } else {
                Vec::new()
            },
            detail,
        })
    }

    async fn list_windows(&self, app: Option<&str>) -> AppResult<Vec<ComputerWindowInfo>> {
        let (epoch, _guard, _pending) = self.acquire_op().await?;
        let entries = self.fetch_windows_internal(app, epoch).await?;
        Ok(entries.into_iter().map(|e| e.info).collect())
    }

    async fn snapshot(&self, req: &ComputerSnapshotRequest) -> AppResult<ComputerSnapshotResult> {
        let (epoch, _guard, _pending) = self.acquire_op().await?;
        let snap = self.capture_raw_snapshot(req, epoch).await?;
        let surface = req
            .surface
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "window".to_string());

        let cache_key = snapshot_scope_key(
            if snap.app.is_empty() {
                req.app.as_deref()
            } else {
                Some(snap.app.as_str())
            },
            Some(snap.window_id.as_str()),
            Some(surface.as_str()),
            req.root_ref.as_deref(),
            req.interactive_only,
            req.compact,
            req.skeleton,
            req.max_depth,
        );

        let previous = self.baselines.read().await.get(&cache_key).cloned();
        let (returned_tree, diff) = if req.diff_from_last {
            if let Some(prev) = previous {
                (
                    None,
                    Some(compute_tree_diff(
                        &prev.snapshot_id,
                        &prev.tree,
                        &snap.snapshot_id,
                        &snap.tree,
                    )),
                )
            } else {
                (Some(snap.tree.clone()), None)
            }
        } else {
            let optional_diff = previous.map(|prev| {
                compute_tree_diff(&prev.snapshot_id, &prev.tree, &snap.snapshot_id, &snap.tree)
            });
            (Some(snap.tree.clone()), optional_diff)
        };

        self.store_baseline(
            cache_key,
            CachedSnapshot {
                snapshot_id: snap.snapshot_id.clone(),
                tree: snap.tree,
            },
        )
        .await;

        Ok(ComputerSnapshotResult {
            snapshot_id: snap.snapshot_id,
            app: snap.app,
            window_id: Some(snap.window_id),
            surface,
            complete: snap.complete,
            ref_count: snap.ref_count,
            tree: returned_tree,
            diff,
            captured_at: Utc::now().to_rfc3339(),
        })
    }

    async fn execute_action(&self, req: &ComputerActionRequest) -> AppResult<ComputerActionResult> {
        let (epoch, _guard, _pending) = self.acquire_op().await?;
        let resolved_target = self.resolve_action_target(req, epoch).await?;
        let action_call = build_cua_action_call(req, resolved_target)?;

        let verify_scope = if req.verify_effect && req.action.supports_noop_verification() {
            let has_target = req.app.as_deref().is_some_and(|s| !s.trim().is_empty())
                || req
                    .window_id
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty())
                || resolved_target.is_some();
            if has_target {
                let snap_req = ComputerSnapshotRequest {
                    app: req.app.clone(),
                    window_id: req
                        .window_id
                        .clone()
                        .or_else(|| resolved_target.map(|(_, w)| w.to_string())),
                    window_title: req.window_title.clone(),
                    surface: Some("window".to_string()),
                    interactive_only: false,
                    compact: true,
                    max_depth: Some(10),
                    timeout_ms: Some(3_000),
                    ..Default::default()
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
                let cached = self.baselines.read().await.get(&key).cloned();
                let pre = match cached {
                    Some(prev) => Some(prev),
                    None => match self.capture_raw_snapshot(&snap_req, epoch).await {
                        Ok(snap) => Some(CachedSnapshot {
                            snapshot_id: snap.snapshot_id,
                            tree: snap.tree,
                        }),
                        Err(err @ AppError::Cancelled(_)) => return Err(err),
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

        self.check_epoch(epoch)?;
        let (reply, _, _) = self
            .call_tool(
                action_call.tool_name,
                action_call.arguments,
                req.timeout_ms,
                epoch,
                false,
            )
            .await?;
        let parsed =
            parse_cua_action_reply(action_call.tool_name, &reply, extract_opened_surfaces)?;

        if parsed.ok && action_call.activate_after_launch {
            if let Some(pid) = parsed.launched_pid {
                self.check_epoch(epoch)?;
                let (act_reply, _, _) = self
                    .call_tool(
                        "bring_to_front",
                        json!({ "pid": pid }),
                        req.timeout_ms,
                        epoch,
                        false,
                    )
                    .await?;
                parse_cua_action_reply("bring_to_front", &act_reply, extract_opened_surfaces)?;
            }
        }

        let mut tree_diff = None;
        let mut suspected_noop = parsed.effect == CuaActionEffect::SuspectedNoop;
        let mut noop_reason = suspected_noop.then(|| {
            parsed.noop_hint.clone().unwrap_or_else(|| {
                format!(
                    "cua-driver reported effect='suspected_noop' on '{}'",
                    action_call.tool_name
                )
            })
        });

        if parsed.ok {
            if let Some((snap_req, key, pre)) = verify_scope {
                match self.capture_raw_snapshot(&snap_req, epoch).await {
                    Ok(post) => {
                        let diff = compute_tree_diff(
                            &pre.snapshot_id,
                            &pre.tree,
                            &post.snapshot_id,
                            &post.tree,
                        );
                        self.store_baseline(
                            key,
                            CachedSnapshot {
                                snapshot_id: post.snapshot_id,
                                tree: post.tree,
                            },
                        )
                        .await;
                        if !suspected_noop
                            && parsed.opened_surfaces.is_empty()
                            && !diff.changed
                            && !parsed.proven_by_evidence
                        {
                            suspected_noop = true;
                            noop_reason = Some(format!(
                                "Action '{}' completed ({}) with 0 post-action AX tree/observation changes ({}) and no opened surfaces. Verify element state, try a different target, or escalate to foreground (headed: true) if this surface ignores background input.",
                                req.action.action_name(),
                                parsed.effect.as_str(),
                                diff.summary
                            ));
                        }
                        tree_diff = Some(diff);
                    }
                    Err(err @ AppError::Cancelled(_)) => return Err(err),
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

        Ok(ComputerActionResult {
            ok: parsed.ok,
            command: action_call.tool_name.to_string(),
            headed: req.headed,
            effect: Some(parsed.effect),
            delivery: parsed.delivery_mode,
            retry: parsed.retry,
            suspected_noop,
            noop_reason,
            tree_diff,
            opened_surfaces: parsed.opened_surfaces,
            raw_data: parsed.raw_data,
            error_code: parsed.error_code,
            error_message: parsed.error_message,
            executed_at: Utc::now().to_rfc3339(),
        })
    }

    async fn screenshot(
        &self,
        req: &ComputerScreenshotRequest,
    ) -> AppResult<ComputerScreenshotResult> {
        let (epoch, _guard, _pending) = self.acquire_op().await?;
        let (tool_name, args, resolved_app, resolved_wid) = if req.screen.is_some() {
            ("get_desktop_state", json!({}), None, None)
        } else {
            let (pid, wid_num, wid_str, app_name) = self
                .resolve_window_target(req.app.as_deref(), req.window_id.as_deref(), None, epoch)
                .await?;
            (
                "get_window_state",
                json!({
                    "pid": pid,
                    "window_id": wid_num,
                    "include_screenshot": true,
                    "include_accessibility_tree": false,
                    "display_only": true,
                }),
                Some(app_name),
                Some(wid_str),
            )
        };

        let (reply, _, _) = self
            .call_tool(tool_name, args, Some(10_000), epoch, true)
            .await?;
        if reply.is_error {
            let (code, msg) = extract_refusal(&reply, "SCREENSHOT_FAILED")?;
            return Err(AppError::coded(
                "CMP-066",
                classify_cua_error(Some(&code)),
                format!("cua-driver {tool_name} screenshot failed ({code}): {msg}"),
            ));
        }

        let sc = reply
            .structured
            .as_ref()
            .ok_or_else(|| malformed(format!("{tool_name} returned no structuredContent")))?;
        let Some(sc_obj) = sc.as_object() else {
            return Err(malformed(format!(
                "{tool_name} structuredContent is not an object"
            )));
        };

        let base64_png = reply.image_png_base64.as_deref().ok_or_else(|| {
            AppError::coded(
                "CMP-067",
                ErrorClass::Bug,
                format!("cua-driver {tool_name} succeeded without an image/png content block"),
            )
        })?;
        let bounded = bound_screenshot(base64_png)?;

        let raw_scale = match sc_obj
            .get("screenshot_scale")
            .or_else(|| sc_obj.get("scale_factor"))
        {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_f64()
                    .filter(|s| *s > 0.0 && s.is_finite())
                    .ok_or_else(|| malformed(format!("invalid screenshot scale {v}")))?,
            ),
        };
        let scale_factor = raw_scale.map(|scale| scale * bounded.ratio);

        Ok(ComputerScreenshotResult {
            app: req.app.clone().or(resolved_app),
            window_id: req.window_id.clone().or(resolved_wid),
            mime_type: "image/png".to_string(),
            width: Some(bounded.width),
            height: Some(bounded.height),
            scale_factor,
            base64_png: bounded.base64_png,
            captured_at: Utc::now().to_rfc3339(),
        })
    }

    async fn cancel_active(&self) -> AppResult<bool> {
        let had_active = {
            let active = self
                .active_cancels
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let next = self.stop_epoch.fetch_add(1, Ordering::SeqCst) + 1;
            self.stop_tx.send_replace(next);
            for tx in active.values() {
                if let Err(err) = tx.send(true) {
                    tracing::debug!(code = "CMP-058", error = %err, "Cancel receiver already dropped");
                }
            }
            !active.is_empty() || self.pending_ops.load(Ordering::SeqCst) > 0
        };
        if let Ok(mut guard) = self.session.try_lock() {
            if let Some(mut idle) = guard.take() {
                idle.rpc.terminate().await;
                if let Ok(mut wc) = self.window_cache.try_write() {
                    wc.clear();
                }
                if let Ok(mut so) = self.snapshot_owners.try_write() {
                    so.clear();
                }
            }
        }
        Ok(had_active)
    }
}

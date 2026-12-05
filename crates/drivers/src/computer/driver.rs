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
    parse_window_snapshot, snapshot_scope_key, McpToolReply, ParsedWindowSnapshot,
    MCP_PROTOCOL_VERSION,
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

type WindowOwner = (u32, u64, String);

#[derive(Default)]
struct DriverCaches {
    windows: HashMap<String, WindowOwner>,
    owners: HashMap<String, WindowOwner>,
    baselines: HashMap<String, CachedSnapshot>,
}

struct DriverShared {
    op_lock: Mutex<()>,
    session: Mutex<Option<CuaMcpSession>>,
    next_call_id: AtomicU64,
    stop_epoch: AtomicU64,
    stop_tx: watch::Sender<u64>,
    pending_ops: AtomicU64,
    active_cancels: StdMutex<HashMap<u64, watch::Sender<bool>>>,
    caches: RwLock<DriverCaches>,
}

fn req_scope_key(
    req: &ComputerSnapshotRequest,
    app: Option<&str>,
    wid: Option<&str>,
    surface: Option<&str>,
) -> String {
    snapshot_scope_key(
        app,
        wid,
        surface.or(req.surface.as_deref()),
        req.root_ref.as_deref(),
        req.interactive_only,
        req.compact,
        req.skeleton,
        req.max_depth,
    )
}

fn trim_opt(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim).filter(|s| !s.is_empty())
}

fn require_structured<'a>(
    reply: &'a McpToolReply,
    tool: &str,
    code: &'static str,
    def_refusal: &str,
) -> AppResult<&'a Value> {
    if reply.is_error {
        let (rc, msg) = extract_refusal(reply, def_refusal)?;
        return Err(AppError::coded(
            code,
            classify_cua_error(Some(&rc)),
            format!("cua-driver {tool} failed ({rc}): {msg}"),
        ));
    }
    reply
        .structured
        .as_ref()
        .ok_or_else(|| malformed(format!("{tool} returned no structuredContent")))
}

/// Production [`ComputerDriver`] driving a persistent `cua-driver mcp` subprocess over stdio JSON-RPC 2.0.
#[derive(Clone)]
pub struct CuaDriver {
    config: CuaDriverConfig,
    state_root: Option<PathBuf>,
    shared: Arc<DriverShared>,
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
            shared: Arc::new(DriverShared {
                op_lock: Mutex::new(()),
                session: Mutex::new(None),
                next_call_id: AtomicU64::new(1),
                stop_epoch: AtomicU64::new(0),
                stop_tx,
                pending_ops: AtomicU64::new(0),
                active_cancels: StdMutex::new(HashMap::new()),
                caches: RwLock::new(DriverCaches::default()),
            }),
        }
    }

    pub fn with_state_root(mut self, root: PathBuf) -> Self {
        self.state_root = Some(root);
        self
    }

    fn check_epoch(&self, observed: u64) -> AppResult<()> {
        (self.shared.stop_epoch.load(Ordering::SeqCst) == observed)
            .then_some(())
            .ok_or_else(cancelled_error)
    }

    async fn acquire_op(
        &self,
    ) -> AppResult<(u64, tokio::sync::MutexGuard<'_, ()>, PendingOpGuard<'_>)> {
        let s = &*self.shared;
        let observed = s.stop_epoch.load(Ordering::SeqCst);
        s.pending_ops.fetch_add(1, Ordering::SeqCst);
        let pending = PendingOpGuard {
            counter: &s.pending_ops,
        };
        let mut rx = s.stop_tx.subscribe();
        self.check_epoch(observed)?;
        let guard = tokio::select! {
            biased;
            () = wait_epoch_changed(&mut rx, observed) => return Err(cancelled_error()),
            guard = s.op_lock.lock() => guard,
        };
        self.check_epoch(observed)?;
        Ok((observed, guard, pending))
    }

    async fn clear_session_caches(&self) {
        let mut c = self.shared.caches.write().await;
        c.windows.clear();
        c.owners.clear();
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
        let init_params = json!({
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "noexp", "version": "0.1.0" },
        });
        let init_res = rpc
            .request("initialize", init_params, timeout, Some(cancel_rx.clone()))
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
        tool: &str,
        mut args: Value,
        timeout_ms: Option<u32>,
        epoch: u64,
        retry_on_crash: bool,
    ) -> AppResult<(McpToolReply, Option<String>)> {
        self.check_epoch(epoch)?;
        let bin = resolve_cua_driver_binary(&self.config)?;
        let timeout = Duration::from_millis(
            timeout_ms
                .map_or(self.config.timeout_ms, u64::from)
                .clamp(500, 120_000),
        );
        if let Some(sid) = trim_opt(self.config.session_id.as_deref()) {
            if let Some(obj) = args.as_object_mut() {
                obj.entry("session".to_string())
                    .or_insert_with(|| Value::String(sid.to_string()));
            }
        }

        let s = &*self.shared;
        let call_id = s.next_call_id.fetch_add(1, Ordering::Relaxed);
        let (cancel_tx, cancel_rx) = watch::channel(false);
        {
            let mut active = s.active_cancels.lock().unwrap_or_else(|p| p.into_inner());
            self.check_epoch(epoch)?;
            active.insert(call_id, cancel_tx);
        }
        let _active_guard = ActiveCancelGuard {
            map: &s.active_cancels,
            call_id,
        };

        for attempt in 0..2 {
            if *cancel_rx.borrow() || s.stop_epoch.load(Ordering::SeqCst) != epoch {
                return Err(cancelled_error());
            }
            let (live, stale) = match s.session.lock().await.take() {
                Some(mut cur) => {
                    if cur.binary_path == bin && cur.rpc.is_alive() {
                        (Some(cur), None)
                    } else {
                        (None, Some(cur))
                    }
                }
                None => (None, None),
            };
            let mut session = match live {
                Some(cur) => cur,
                None => {
                    if let Some(mut dead) = stale {
                        dead.rpc.terminate().await;
                    }
                    self.clear_session_caches().await;
                    match self.spawn_and_handshake(&bin, timeout, &cancel_rx).await {
                        Ok(fresh) => fresh,
                        Err(JsonRpcError::TransportClosed { stderr_tail }) if attempt == 0 => {
                            tracing::warn!(code = "CMP-056", tool, stderr = %stderr_tail, "cua-driver mcp exited during initialize; restarting once");
                            continue;
                        }
                        Err(err) => return Err(map_jsonrpc_error(err, "initialize")),
                    }
                }
            };

            if *cancel_rx.borrow() || s.stop_epoch.load(Ordering::SeqCst) != epoch {
                session.rpc.terminate().await;
                self.clear_session_caches().await;
                return Err(cancelled_error());
            }

            match session
                .rpc
                .request(
                    "tools/call",
                    json!({ "name": tool, "arguments": args }),
                    timeout,
                    Some(cancel_rx.clone()),
                )
                .await
            {
                Ok(raw_val) => {
                    let ver = session.server_version.clone();
                    *s.session.lock().await = Some(session);
                    return Ok((parse_mcp_tool_reply(&raw_val)?, ver));
                }
                Err(JsonRpcError::TransportClosed { stderr_tail })
                    if retry_on_crash && attempt == 0 =>
                {
                    self.clear_session_caches().await;
                    tracing::warn!(code = "CMP-056", tool, stderr = %stderr_tail, "cua-driver mcp crashed during read-only tools/call; restarting once");
                }
                Err(err) => {
                    if matches!(err, JsonRpcError::RemoteError { .. }) {
                        *s.session.lock().await = Some(session);
                    } else {
                        self.clear_session_caches().await;
                    }
                    return Err(map_jsonrpc_error(err, tool));
                }
            }
        }
        Err(repeated_crash_error(tool))
    }

    async fn fetch_windows(
        &self,
        app: Option<&str>,
        epoch: u64,
    ) -> AppResult<Vec<(ComputerWindowInfo, u64)>> {
        let clean_app = trim_opt(app);
        let args = clean_app.map_or_else(|| json!({}), |a| json!({ "app": a }));
        let (reply, _) = self
            .call_tool("list_windows", args, Some(8_000), epoch, true)
            .await?;
        let parsed = parse_window_list(
            require_structured(&reply, "list_windows", "CMP-063", "LIST_WINDOWS_FAILED")?,
            clean_app.is_none(),
        )?
        .into_iter()
        .map(|entry| (entry.info, entry.window_id_num))
        .collect::<Vec<_>>();
        let mut caches = self.shared.caches.write().await;
        if clean_app.is_none() {
            caches.windows.clear();
        }
        for (info, wid_num) in &parsed {
            insert_bounded(
                &mut caches.windows,
                MAX_CACHED_WINDOWS,
                info.id.clone(),
                (info.pid, *wid_num, info.app_name.clone()),
            );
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
        let clean_wid = trim_opt(window_id);
        {
            let caches = self.shared.caches.read().await;
            if let Some((sid, _)) = trim_opt(root_ref).and_then(parse_element_token) {
                if let Some((pid, wid_num, app_name)) = caches.owners.get(sid).cloned() {
                    return Ok((pid, wid_num, wid_num.to_string(), app_name));
                }
            }
            if let Some(wid) = clean_wid {
                if let Some((pid, wid_num, app_name)) = caches.windows.get(wid).cloned() {
                    return Ok((pid, wid_num, wid.to_string(), app_name));
                }
            }
        }
        let entries = self.fetch_windows(trim_opt(app), epoch).await?;
        let chosen = if let Some(wid) = clean_wid {
            entries.into_iter().find(|(info, _)| info.id == wid)
        } else {
            entries
                .iter()
                .position(|(w, _)| w.is_focused)
                .or_else(|| entries.iter().position(|(w, _)| w.visible))
                .or((!entries.is_empty()).then_some(0))
                .and_then(|i| entries.into_iter().nth(i))
        };
        let (info, wid_num) = chosen.ok_or_else(|| {
            AppError::coded(
                "CMP-062",
                ErrorClass::UserFixable,
                "Target desktop window not found in live window inventory",
            )
        })?;
        Ok((info.pid, wid_num, info.id, info.app_name))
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
        let mut args = json!({ "pid": pid, "window_id": wid_num, "tree_format": "both", "include_screenshot": false });
        if let Some(depth) = req.max_depth {
            args["max_depth"] = Value::from(depth.clamp(1, 32));
        }
        if let Some(tms) = req.timeout_ms {
            args["timeout_ms"] = Value::from(tms.clamp(500, 60_000));
        }
        let (reply, _) = self
            .call_tool("get_window_state", args, req.timeout_ms, epoch, true)
            .await?;
        let sc = require_structured(&reply, "get_window_state", "CMP-062", "SNAPSHOT_FAILED")?;
        let parsed = parse_window_snapshot(
            sc,
            Some(&resolved_app),
            Some(&wid_str),
            req.interactive_only,
            req.skeleton,
            req.max_depth,
            req.include_bounds,
        )?;
        let owner = (parsed.pid, parsed.window_id_num, parsed.app.clone());
        let mut caches = self.shared.caches.write().await;
        insert_bounded(
            &mut caches.owners,
            MAX_SNAPSHOT_OWNERS,
            parsed.snapshot_id.clone(),
            owner.clone(),
        );
        insert_bounded(
            &mut caches.windows,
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
        let wid_opt = trim_opt(match &req.action {
            ComputerAction::PressKey { window_id, .. }
            | ComputerAction::FocusWindow { window_id, .. } => {
                window_id.as_deref().or(req.window_id.as_deref())
            }
            _ => req.window_id.as_deref(),
        });
        let app_opt = trim_opt(match &req.action {
            ComputerAction::PressKey { app, .. } | ComputerAction::FocusWindow { app, .. } => {
                app.as_deref().or(req.app.as_deref())
            }
            ComputerAction::CloseApp { app, .. } => Some(app.as_str()),
            ComputerAction::LaunchApp { .. } => return Ok(None),
            _ => req.app.as_deref(),
        });

        if let Some(tok) = action_element_token(&req.action) {
            let caches = self.shared.caches.read().await;
            if let Some((sid, _)) = parse_element_token(tok) {
                if let Some(&(p, w, _)) = caches.owners.get(sid) {
                    return Ok(Some((p, w)));
                }
            }
            return Ok(wid_opt.and_then(|wid| caches.windows.get(wid).map(|&(p, w, _)| (p, w))));
        }
        if wid_opt.is_none() && app_opt.is_none() {
            return Ok(None);
        }
        if let ComputerAction::CloseApp { app, .. } = &req.action {
            if app.trim().is_empty() || app.trim().starts_with('-') {
                return Err(AppError::InvalidInput(format!("Invalid app '{app}'")));
            }
        }
        let (pid, wid_num, _, _) = self
            .resolve_window_target(app_opt, wid_opt, None, epoch)
            .await?;
        Ok(Some((pid, wid_num)))
    }

    async fn store_baseline(&self, key: String, snap: CachedSnapshot) {
        insert_bounded(
            &mut self.shared.caches.write().await.baselines,
            MAX_CACHED_BASELINES,
            key,
            snap,
        );
    }
}

#[async_trait]
impl ComputerDriver for CuaDriver {
    async fn is_available(&self) -> bool {
        resolve_cua_driver_binary(&self.config).is_ok()
    }

    async fn status(&self) -> AppResult<ComputerStatus> {
        let unavail = |bin: Option<&Path>, version, permissions, detail| ComputerStatus {
            available: false,
            binary_path: bin.map(|p| p.display().to_string()),
            version,
            platform: None,
            permissions,
            supported_surfaces: Vec::new(),
            detail: Some(detail),
        };
        let bin = match resolve_cua_driver_binary(&self.config) {
            Ok(b) => b,
            Err(err) => {
                return Ok(unavail(
                    None,
                    None,
                    ComputerPermissions::default(),
                    err.to_string(),
                ))
            }
        };

        let (epoch, _guard, _pending) = self.acquire_op().await?;
        let (perm_reply, init_ver) = self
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
            return Ok(unavail(
                Some(&bin),
                init_ver,
                ComputerPermissions::default(),
                msg,
            ));
        }
        let permissions = parse_cua_permissions(
            perm_reply
                .structured
                .as_ref()
                .ok_or_else(|| malformed("check_permissions returned no structuredContent"))?,
        )?;

        let (health_reply, _) = self
            .call_tool("health_report", json!({}), Some(5_000), epoch, true)
            .await?;
        if health_reply.is_error {
            let (_, msg) = extract_refusal(&health_reply, "HEALTH_FAILED")?;
            return Ok(unavail(Some(&bin), init_ver, permissions, msg));
        }
        let health = parse_health_report(
            health_reply
                .structured
                .as_ref()
                .ok_or_else(|| malformed("health_report returned no structuredContent"))?,
        )?;

        let ax_denied = permissions.accessibility == ComputerPermissionState::Denied;
        let available = !ax_denied && health.overall != "failed";
        let detail = (!available)
            .then(|| {
                health
                    .failure_detail
                    .or_else(|| ax_denied.then(|| "Accessibility permission is denied".into()))
            })
            .flatten();

        Ok(ComputerStatus {
            available,
            binary_path: Some(bin.display().to_string()),
            version: health.version.or(init_ver),
            platform: health.platform,
            permissions,
            supported_surfaces: if available {
                vec!["window".into(), "desktop".into()]
            } else {
                Vec::new()
            },
            detail,
        })
    }

    async fn list_windows(&self, app: Option<&str>) -> AppResult<Vec<ComputerWindowInfo>> {
        let (epoch, _guard, _pending) = self.acquire_op().await?;
        Ok(self
            .fetch_windows(app, epoch)
            .await?
            .into_iter()
            .map(|(info, _)| info)
            .collect())
    }

    async fn snapshot(&self, req: &ComputerSnapshotRequest) -> AppResult<ComputerSnapshotResult> {
        let (epoch, _guard, _pending) = self.acquire_op().await?;
        let snap = self.capture_raw_snapshot(req, epoch).await?;
        let surface = req
            .surface
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "window".into());
        let eff_app = (!snap.app.is_empty())
            .then_some(snap.app.as_str())
            .or(req.app.as_deref());
        let key = req_scope_key(req, eff_app, Some(&snap.window_id), Some(&surface));

        let previous = self.shared.caches.read().await.baselines.get(&key).cloned();
        let diff = previous.map(|previous| {
            compute_tree_diff(
                &previous.snapshot_id,
                &previous.tree,
                &snap.snapshot_id,
                &snap.tree,
            )
        });
        let tree = (!(req.diff_from_last && diff.is_some())).then(|| snap.tree.clone());
        self.store_baseline(
            key,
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
            tree,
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
                let cached = self.shared.caches.read().await.baselines.get(&key).cloned();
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
        let (reply, _) = self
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
                let (act_reply, _) = self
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
        let (tool, args, resolved_app, resolved_wid) = if req.screen.is_some() {
            ("get_desktop_state", json!({}), None, None)
        } else {
            let (pid, wid_num, wid_str, app_name) = self
                .resolve_window_target(req.app.as_deref(), req.window_id.as_deref(), None, epoch)
                .await?;
            let q = json!({ "pid": pid, "window_id": wid_num, "include_screenshot": true, "include_accessibility_tree": false, "display_only": true });
            ("get_window_state", q, Some(app_name), Some(wid_str))
        };

        let (reply, _) = self
            .call_tool(tool, args, Some(10_000), epoch, true)
            .await?;
        let sc = require_structured(&reply, tool, "CMP-066", "SCREENSHOT_FAILED")?;
        let sc_obj = sc
            .as_object()
            .ok_or_else(|| malformed("screenshot metadata is not an object"))?;
        let base64_png = reply.image_png_base64.as_deref().ok_or_else(|| {
            AppError::coded(
                "CMP-067",
                ErrorClass::Bug,
                format!("cua-driver {tool} succeeded without an image/png content block"),
            )
        })?;
        let bounded = bound_screenshot(base64_png)?;
        let raw_scale = match sc_obj
            .get("screenshot_scale")
            .or_else(|| sc_obj.get("scale_factor"))
        {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_f64()
                    .filter(|scale| *scale > 0.0 && scale.is_finite())
                    .ok_or_else(|| malformed(format!("invalid screenshot scale {value}")))?,
            ),
        };

        Ok(ComputerScreenshotResult {
            app: req.app.clone().or(resolved_app),
            window_id: req.window_id.clone().or(resolved_wid),
            mime_type: "image/png".to_string(),
            width: Some(bounded.width),
            height: Some(bounded.height),
            scale_factor: raw_scale.map(|scale| scale * bounded.ratio),
            base64_png: bounded.base64_png,
            captured_at: Utc::now().to_rfc3339(),
        })
    }

    async fn cancel_active(&self) -> AppResult<bool> {
        let s = &*self.shared;
        let had_active = {
            let active = s.active_cancels.lock().unwrap_or_else(|p| p.into_inner());
            let next = s.stop_epoch.fetch_add(1, Ordering::SeqCst) + 1;
            s.stop_tx.send_replace(next);
            for tx in active.values() {
                if let Err(err) = tx.send(true) {
                    tracing::debug!(code = "CMP-058", error = %err, "Cancel receiver already dropped");
                }
            }
            !active.is_empty() || s.pending_ops.load(Ordering::SeqCst) > 0
        };
        if let Ok(mut guard) = s.session.try_lock() {
            if let Some(mut idle) = guard.take() {
                idle.rpc.terminate().await;
            }
        }
        self.clear_session_caches().await;
        Ok(had_active)
    }
}

#[cfg(test)]
mod boundary_tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn cancellation_waits_for_cached_target_readers_and_invalidates_targets() {
        let driver = CuaDriver::default();
        {
            let mut caches = driver.shared.caches.write().await;
            caches
                .windows
                .insert("window".into(), (42, 7, "app".into()));
            caches
                .owners
                .insert("snapshot".into(), (42, 7, "app".into()));
        }
        let reader = driver.shared.caches.read().await;
        let cancelling = driver.clone();
        let task = tokio::spawn(async move { cancelling.cancel_active().await });
        tokio::task::yield_now().await;
        assert!(
            !task.is_finished(),
            "cancellation must wait for cache invalidation"
        );
        drop(reader);
        task.await.unwrap().unwrap();
        let caches = driver.shared.caches.read().await;
        assert!(caches.windows.is_empty());
        assert!(caches.owners.is_empty());
    }

    #[test]
    fn action_reply_rejects_malformed_shapes_counts_and_evidence() {
        let base = json!({"effect": "confirmed", "route": "accessibility",
            "delivery": {"mode": "background"}, "evidence": [{"kind": "value_readback"}]});
        let mut invalid = Vec::new();
        for (key, value) in [
            (
                "delivery",
                json!({"mode": "background", "delivered_count": "1"}),
            ),
            (
                "evidence",
                json!([{"kind": "value_readback", "detail": 123}]),
            ),
            ("delivery", json!(["background"])),
            ("evidence", json!([["value_readback"]])),
            ("effect", json!({"confirmed": null})),
        ] {
            let mut value_with_error = base.clone();
            value_with_error[key] = value;
            invalid.push(value_with_error);
        }
        for value in invalid {
            let reply = McpToolReply {
                is_error: false,
                text: None,
                image_png_base64: None,
                structured: Some(value.clone()),
            };
            let result = parse_cua_action_reply("click", &reply, extract_opened_surfaces);
            assert!(result.is_err(), "malformed action was accepted: {value}");
            assert_eq!(result.unwrap_err().code(), "CMP-068");
        }
    }
}

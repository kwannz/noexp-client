//! Multiplexed stdio subprocess transport & environment allowlist for MCP plugins (M15 Card 5.2).
//!
//! Architecture:
//! - One stdio connection per plugin, NO global lock serializing tool calls.
//! - Dedicated writer `Mutex<ChildStdin>` held ONLY while writing a single framed JSON-RPC line.
//! - Single background stdout reader task parsing every line as untrusted external input and
//!   dispatching responses by JSON-RPC `id` to `HashMap<u64, oneshot::Sender<AppResult<Value>>>`.
//! - Strict 1:1 request-response invariant: an unregistered `id` or duplicate second response for
//!   an already-resolved `id` immediately triggers `on_defect` (logs `PLG-011`, kills & disables).
//! - Crash/exit invariant: stdout EOF immediately fails ALL waiting requests with `PLG-004`.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::{oneshot, watch, Mutex};

use kernel::{AppError, AppResult, ErrorClass, LogSink, PluginManifest};

use super::hash::{sanitize_plugin_tool_description, EntryFileStamp};
use super::rpc::{emit_plugin_log, parse_untrusted_stdout_line, ParsedInboundLine, ToolsListPage};
use kernel::PluginToolInfo;

const CANCEL_GRACE_MS: u64 = 350;
const MAX_TOOLS_LIST_PAGES: usize = 100;

#[derive(Debug, Clone)]
pub(crate) struct ClosedErrorInfo {
    pub(crate) code: &'static str,
    pub(crate) class: ErrorClass,
    pub(crate) message: String,
}

impl ClosedErrorInfo {
    pub(crate) fn new(code: &'static str, class: ErrorClass, message: impl Into<String>) -> Self {
        Self {
            code,
            class,
            message: message.into(),
        }
    }

    pub(crate) fn to_app_error(&self) -> AppError {
        AppError::coded(self.code, self.class, self.message.clone())
    }
}

pub(crate) struct PendingRpcState {
    inflight: HashMap<u64, oneshot::Sender<AppResult<Value>>>,
    resolved_ids: HashSet<u64>,
    closed_error: Option<ClosedErrorInfo>,
}

impl PendingRpcState {
    fn new() -> Self {
        Self {
            inflight: HashMap::new(),
            resolved_ids: HashSet::new(),
            closed_error: None,
        }
    }
}

pub(crate) type DefectCallback = Arc<dyn Fn(String, u64, String) + Send + Sync>;
pub(crate) type ExitCallback = Arc<dyn Fn(String, u64, bool) + Send + Sync>;

pub(crate) struct PluginProcess {
    pub(crate) instance_id: u64,
    pub(crate) manifest: PluginManifest,
    pub(crate) entry_stamp: StdMutex<Option<EntryFileStamp>>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) pid: Option<u32>,
    stdin: Mutex<ChildStdin>,
    child: Mutex<Option<Child>>,
    pending: StdMutex<PendingRpcState>,
    next_rpc_id: AtomicU64,
    alive: AtomicBool,
    cleanly_stopped: AtomicBool,
    pub(crate) last_activity: Arc<StdMutex<Instant>>,
    pub(crate) in_flight: Arc<AtomicUsize>,
    pub(crate) shutdown_tx: watch::Sender<bool>,
    log_sink: Option<Arc<dyn LogSink>>,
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

impl PluginProcess {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn spawn_multiplexed(
        instance_id: u64,
        manifest: PluginManifest,
        entry_stamp: Option<EntryFileStamp>,
        pid: Option<u32>,
        child: Child,
        stdin: ChildStdin,
        stdout: ChildStdout,
        stderr: ChildStderr,
        log_sink: Option<Arc<dyn LogSink>>,
        on_defect: DefectCallback,
        on_exit: ExitCallback,
    ) -> Arc<Self> {
        let (shutdown_tx, _shutdown_rx) = watch::channel(false);
        let plugin_id = manifest.id.clone();
        let stderr_sink = log_sink.clone();
        let proc = Arc::new(Self {
            instance_id,
            manifest,
            entry_stamp: StdMutex::new(entry_stamp),
            pid,
            stdin: Mutex::new(stdin),
            child: Mutex::new(Some(child)),
            pending: StdMutex::new(PendingRpcState::new()),
            next_rpc_id: AtomicU64::new(1),
            alive: AtomicBool::new(true),
            cleanly_stopped: AtomicBool::new(false),
            last_activity: Arc::new(StdMutex::new(Instant::now())),
            in_flight: Arc::new(AtomicUsize::new(0)),
            shutdown_tx,
            log_sink,
        });

        Self::spawn_stderr_reader(plugin_id, stderr, stderr_sink);
        Self::spawn_stdout_reader(Arc::clone(&proc), stdout, on_defect, on_exit);
        proc
    }

    fn spawn_stderr_reader(
        plugin_id: String,
        stderr: ChildStderr,
        log_sink: Option<Arc<dyn LogSink>>,
    ) {
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line).await {
                    Ok(0) => break,
                    Err(err) => {
                        emit_plugin_log(
                            log_sink.as_ref(),
                            "debug",
                            &plugin_id,
                            &format!("[stderr] stream closed: {err}"),
                        );
                        break;
                    }
                    Ok(_bytes) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        emit_plugin_log(
                            log_sink.as_ref(),
                            "warn",
                            &plugin_id,
                            &format!("[stderr] {trimmed}"),
                        );
                    }
                }
            }
        });
    }

    fn lock_pending(&self) -> std::sync::MutexGuard<'_, PendingRpcState> {
        match self.pending.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub(crate) fn recorded_entry_stamp(&self) -> Option<EntryFileStamp> {
        match self.entry_stamp.lock() {
            Ok(guard) => *guard,
            Err(poisoned) => *poisoned.into_inner(),
        }
    }

    pub(crate) fn update_entry_stamp(&self, stamp: Option<EntryFileStamp>) {
        let mut guard = match self.entry_stamp.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = stamp;
    }

    pub(crate) fn is_alive_flag(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    pub(crate) async fn check_exited(&self) -> Option<String> {
        if !self.alive.load(Ordering::Acquire) {
            return Some("process already terminated".to_string());
        }
        let mut child_guard = self.child.lock().await;
        let Some(ref mut child) = *child_guard else {
            return Some("process handle closed".to_string());
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                self.alive.store(false, Ordering::Release);
                Some(format!("exited with {status}"))
            }
            Ok(None) => None,
            Err(err) => {
                self.alive.store(false, Ordering::Release);
                Some(format!("process wait failed: {err}"))
            }
        }
    }

    pub(crate) fn fail_all_waiters(&self, err: ClosedErrorInfo) {
        self.alive.store(false, Ordering::Release);
        let waiters: Vec<(u64, oneshot::Sender<AppResult<Value>>)> = {
            let mut state = self.lock_pending();
            if state.closed_error.is_none() {
                state.closed_error = Some(err.clone());
            }
            state.inflight.drain().collect()
        };
        for (_id, tx) in waiters {
            if tx.send(Err(err.to_app_error())).is_err() {
                tracing::debug!(
                    module = "PLG",
                    plugin_id = %self.manifest.id,
                    "Waiter receiver dropped before crash error delivery"
                );
            }
        }
    }

    pub(crate) async fn stop_and_kill(&self, clean: bool, reason: Option<ClosedErrorInfo>) {
        if clean {
            self.cleanly_stopped.store(true, Ordering::Release);
        }
        self.alive.store(false, Ordering::Release);
        if let Err(err) = self.shutdown_tx.send(true) {
            tracing::debug!(
                module = "PLG",
                plugin_id = %self.manifest.id,
                error = %err,
                "Shutdown channel had no active listeners"
            );
        }
        let fail_err = match reason {
            Some(err) => err,
            None => ClosedErrorInfo::new(
                "PLG-004",
                ErrorClass::Transient,
                format!("Plugin '{}' process was stopped", self.manifest.id),
            ),
        };
        self.fail_all_waiters(fail_err);

        let mut child_guard = self.child.lock().await;
        if let Some(ref mut child) = *child_guard {
            if let Err(err) = child.kill().await {
                tracing::debug!(
                    module = "PLG",
                    plugin_id = %self.manifest.id,
                    error = %err,
                    "Best-effort plugin child kill returned error (may already have exited)"
                );
            }
        }
    }

    async fn write_json_line(&self, payload: &Value) -> AppResult<()> {
        let mut serialized = serde_json::to_string(payload).map_err(|err| {
            AppError::coded(
                "PLG-005",
                ErrorClass::Bug,
                format!("Failed to serialize MCP JSON-RPC payload: {err}"),
            )
        })?;
        serialized.push('\n');

        // Writer lock held ONLY for writing and flushing this single framed line.
        let mut stdin = self.stdin.lock().await;
        stdin.write_all(serialized.as_bytes()).await.map_err(|err| {
            AppError::coded(
                "PLG-004",
                ErrorClass::Transient,
                format!(
                    "Plugin '{}' stdin write failed (process crashed or closed pipe): {err}",
                    self.manifest.id
                ),
            )
        })?;
        stdin.flush().await.map_err(|err| {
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

    pub(crate) async fn send_notification(&self, method: &str, params: Value) -> AppResult<()> {
        let msg = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        self.write_json_line(&msg).await
    }

    async fn wait_for_cancel(cancel_rx: &mut Option<watch::Receiver<bool>>) {
        match cancel_rx {
            Some(rx) => {
                if *rx.borrow() {
                    return;
                }
                while rx.changed().await.is_ok() {
                    if *rx.borrow() {
                        return;
                    }
                }
                std::future::pending::<()>().await;
            }
            None => std::future::pending::<()>().await,
        }
    }

    async fn abort_inflight_with_cancel_notification(
        &self,
        rpc_id: u64,
        reason: &str,
        rx: oneshot::Receiver<AppResult<Value>>,
    ) -> bool {
        if let Err(err) = self
            .send_notification(
                "notifications/cancelled",
                json!({ "requestId": rpc_id, "reason": reason }),
            )
            .await
        {
            emit_plugin_log(
                self.log_sink.as_ref(),
                "warn",
                &self.manifest.id,
                &format!("Failed to send notifications/cancelled for id {rpc_id}: {err}"),
            );
        }

        // Wait up to CANCEL_GRACE_MS (< 1s total) for cooperative acknowledgement; kill if unresponsive.
        let grace = Duration::from_millis(CANCEL_GRACE_MS);
        match tokio::time::timeout(grace, rx).await {
            Ok(_ack) => {
                // Cooperative plugin acknowledged cancellation cleanly; process stays reusable.
                true
            }
            Err(_unresponsive) => {
                emit_plugin_log(
                    self.log_sink.as_ref(),
                    "warn",
                    &self.manifest.id,
                    &format!(
                        "Plugin unresponsive after notifications/cancelled (id={rpc_id}, reason='{reason}'); killing process"
                    ),
                );
                {
                    let mut state = self.lock_pending();
                    state.inflight.remove(&rpc_id);
                    state.resolved_ids.insert(rpc_id);
                }
                self.stop_and_kill(
                    true,
                    Some(ClosedErrorInfo::new(
                        "PLG-004",
                        ErrorClass::Transient,
                        format!(
                            "Plugin '{}' killed after failing to respond to cancellation ({reason})",
                            self.manifest.id
                        ),
                    )),
                )
                .await;
                false
            }
        }
    }

    pub(crate) async fn send_request(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
        mut cancel_rx: Option<watch::Receiver<bool>>,
    ) -> AppResult<Value> {
        if let Some(ref rx) = cancel_rx {
            if *rx.borrow() {
                return Err(AppError::Cancelled(format!(
                    "Plugin '{}' MCP '{method}' cancelled before dispatch",
                    self.manifest.id
                )));
            }
        }

        if !self.alive.load(Ordering::Acquire) {
            let err = {
                let state = self.lock_pending();
                match &state.closed_error {
                    Some(existing) => existing.to_app_error(),
                    None => AppError::coded(
                        "PLG-004",
                        ErrorClass::Transient,
                        format!("Plugin '{}' process is no longer running", self.manifest.id),
                    ),
                }
            };
            return Err(err);
        }

        let rpc_id = self.next_rpc_id.fetch_add(1, Ordering::Relaxed);
        let (tx, mut rx) = oneshot::channel();
        {
            let mut state = self.lock_pending();
            if let Some(ref closed) = state.closed_error {
                return Err(closed.to_app_error());
            }
            state.inflight.insert(rpc_id, tx);
        }

        self.in_flight.fetch_add(1, Ordering::AcqRel);
        touch_instant(&self.last_activity);

        let req = json!({
            "jsonrpc": "2.0",
            "id": rpc_id,
            "method": method,
            "params": params,
        });

        if let Err(write_err) = self.write_json_line(&req).await {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            {
                let mut state = self.lock_pending();
                state.inflight.remove(&rpc_id);
            }
            return Err(write_err);
        }

        let sleep_fut = tokio::time::sleep(timeout);
        tokio::pin!(sleep_fut);

        let outcome = tokio::select! {
            biased;
            () = Self::wait_for_cancel(&mut cancel_rx) => {
                let confirmed = self
                    .abort_inflight_with_cancel_notification(rpc_id, "Cancelled by user", rx)
                    .await;
                if confirmed {
                    Err(AppError::Cancelled(format!(
                        "Plugin '{}' MCP '{method}' cancelled",
                        self.manifest.id
                    )))
                } else {
                    Err(AppError::Cancelled(format!(
                        "[unconfirmed] Plugin '{}' did not confirm cancellation for MCP '{method}'; local process terminated and external work may still be running",
                        self.manifest.id
                    )))
                }
            }
            recv_res = &mut rx => {
                match recv_res {
                    Ok(res) => res,
                    Err(_closed) => {
                        let state = self.lock_pending();
                        match &state.closed_error {
                            Some(existing) => Err(existing.to_app_error()),
                            None => Err(AppError::coded(
                                "PLG-004",
                                ErrorClass::Transient,
                                format!(
                                    "Plugin '{}' terminated while awaiting MCP '{method}'",
                                    self.manifest.id
                                ),
                            )),
                        }
                    }
                }
            }
            () = &mut sleep_fut => {
                let _confirmed = self
                    .abort_inflight_with_cancel_notification(rpc_id, "Request timed out", rx)
                    .await;
                Err(AppError::coded(
                    "PLG-007",
                    ErrorClass::Transient,
                    format!(
                        "Plugin '{}' timed out after {}ms on MCP '{method}'",
                        self.manifest.id,
                        timeout.as_millis()
                    ),
                ))
            }
        };

        self.in_flight.fetch_sub(1, Ordering::AcqRel);
        touch_instant(&self.last_activity);
        outcome
    }

    /// Discovers all plugin tools via MCP `tools/list`, following `nextCursor` across all pages
    /// until exhausted (M15 Card 5.4).
    pub(crate) async fn discover_tools_paginated(
        &self,
        timeout: Duration,
    ) -> AppResult<Vec<PluginToolInfo>> {
        let plugin_id = self.manifest.id.trim();
        let mut cursor: Option<String> = None;
        let mut seen_cursors: HashSet<String> = HashSet::new();
        let mut seen_names: HashSet<String> = HashSet::new();
        let mut tools: Vec<PluginToolInfo> = Vec::new();

        for _page_idx in 0..MAX_TOOLS_LIST_PAGES {
            let params = match &cursor {
                Some(cur) => json!({ "cursor": cur }),
                None => json!({}),
            };
            let list_result = self.send_request("tools/list", params, timeout, None).await?;
            let page: ToolsListPage = serde_json::from_value(list_result).map_err(|err| {
                AppError::coded(
                    "PLG-005",
                    ErrorClass::UserFixable,
                    format!("Plugin '{plugin_id}' returned invalid tools/list payload: {err}"),
                )
            })?;

            for raw in page.tools {
                let name = raw.name.trim();
                if name.is_empty() || !seen_names.insert(name.to_string()) {
                    continue;
                }
                let raw_desc = match raw.description.as_deref() {
                    Some(desc) => desc,
                    None => "Plugin-provided MCP tool",
                };
                let safe_desc = sanitize_plugin_tool_description(raw_desc);
                let input_schema = match raw.input_schema.filter(|v| v.is_object()) {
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

            let next = page
                .next_cursor
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty());
            match next {
                Some(next_cur) => {
                    if !seen_cursors.insert(next_cur.clone()) {
                        return Err(AppError::coded(
                            "PLG-005",
                            ErrorClass::UserFixable,
                            format!(
                                "Plugin '{plugin_id}' tools/list returned cyclic nextCursor '{next_cur}'"
                            ),
                        ));
                    }
                    cursor = Some(next_cur);
                }
                None => return Ok(tools),
            }
        }

        Err(AppError::coded(
            "PLG-005",
            ErrorClass::UserFixable,
            format!(
                "Plugin '{plugin_id}' tools/list exceeded maximum {MAX_TOOLS_LIST_PAGES} pages"
            ),
        ))
    }

    fn spawn_stdout_reader(
        proc: Arc<Self>,
        stdout: ChildStdout,
        on_defect: DefectCallback,
        on_exit: ExitCallback,
    ) {
        tokio::spawn(async move {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            let plugin_id = proc.manifest.id.clone();

            loop {
                line.clear();
                match reader.read_line(&mut line).await {
                    Ok(0) => {
                        let detail = match proc.check_exited().await {
                            Some(d) => d,
                            None => "closed stdout unexpectedly".to_string(),
                        };
                        let clean = proc.cleanly_stopped.load(Ordering::Acquire);
                        let err = ClosedErrorInfo::new(
                            "PLG-004",
                            ErrorClass::Transient,
                            format!("Plugin '{plugin_id}' terminated ({detail})"),
                        );
                        proc.fail_all_waiters(err);
                        if let Err(send_err) = proc.shutdown_tx.send(true) {
                            tracing::debug!(
                                module = "PLG",
                                plugin_id = %plugin_id,
                                error = %send_err,
                                "Shutdown channel closed on stdout EOF"
                            );
                        }
                        on_exit(plugin_id, proc.instance_id, clean);
                        break;
                    }
                    Err(io_err) => {
                        let clean = proc.cleanly_stopped.load(Ordering::Acquire);
                        let err = ClosedErrorInfo::new(
                            "PLG-004",
                            ErrorClass::Transient,
                            format!("Plugin '{plugin_id}' stdout read failed: {io_err}"),
                        );
                        proc.fail_all_waiters(err);
                        if let Err(send_err) = proc.shutdown_tx.send(true) {
                            tracing::debug!(
                                module = "PLG",
                                plugin_id = %plugin_id,
                                error = %send_err,
                                "Shutdown channel closed on stdout read error"
                            );
                        }
                        on_exit(plugin_id, proc.instance_id, clean);
                        break;
                    }
                    Ok(_n) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        touch_instant(&proc.last_activity);
                        match parse_untrusted_stdout_line(&plugin_id, trimmed) {
                            ParsedInboundLine::Notification { method, params } => {
                                let preview = match params {
                                    Some(p) => p.to_string(),
                                    None => "{}".to_string(),
                                };
                                emit_plugin_log(
                                    proc.log_sink.as_ref(),
                                    "info",
                                    &plugin_id,
                                    &format!("[notification:{method}] {preview}"),
                                );
                            }
                            ParsedInboundLine::Response { id, outcome } => {
                                let dispatch = {
                                    let mut state = proc.lock_pending();
                                    if let Some(tx) = state.inflight.remove(&id) {
                                        state.resolved_ids.insert(id);
                                        Ok(tx)
                                    } else if state.resolved_ids.contains(&id) {
                                        Err(format!(
                                            "PLG-011 protocol defect: duplicate JSON-RPC response for already-resolved id {id}"
                                        ))
                                    } else {
                                        Err(format!(
                                            "PLG-011 protocol defect: unregistered JSON-RPC response id {id}"
                                        ))
                                    }
                                };
                                match dispatch {
                                    Ok(tx) => {
                                        if tx.send(outcome).is_err() {
                                            tracing::debug!(
                                                module = "PLG",
                                                plugin_id = %plugin_id,
                                                rpc_id = id,
                                                "Caller stopped waiting before RPC response arrived"
                                            );
                                        }
                                    }
                                    Err(defect_reason) => {
                                        emit_plugin_log(
                                            proc.log_sink.as_ref(),
                                            "error",
                                            &plugin_id,
                                            &defect_reason,
                                        );
                                        on_defect(
                                            plugin_id.clone(),
                                            proc.instance_id,
                                            defect_reason.clone(),
                                        );
                                        let defect_err = ClosedErrorInfo::new(
                                            "PLG-011",
                                            ErrorClass::UserFixable,
                                            format!(
                                                "Plugin '{plugin_id}' disabled due to protocol defect: {defect_reason}"
                                            ),
                                        );
                                        proc.stop_and_kill(true, Some(defect_err)).await;
                                        break;
                                    }
                                }
                            }
                            ParsedInboundLine::InvalidIdResponse { raw_id } => {
                                let defect_reason = format!(
                                    "PLG-011 protocol defect: invalid/unregistered JSON-RPC response id {raw_id}"
                                );
                                emit_plugin_log(
                                    proc.log_sink.as_ref(),
                                    "error",
                                    &plugin_id,
                                    &defect_reason,
                                );
                                on_defect(
                                    plugin_id.clone(),
                                    proc.instance_id,
                                    defect_reason.clone(),
                                );
                                let defect_err = ClosedErrorInfo::new(
                                    "PLG-011",
                                    ErrorClass::UserFixable,
                                    format!(
                                        "Plugin '{plugin_id}' disabled due to protocol defect: {defect_reason}"
                                    ),
                                );
                                proc.stop_and_kill(true, Some(defect_err)).await;
                                break;
                            }
                            ParsedInboundLine::ParseFailure { maybe_id, error } => {
                                emit_plugin_log(
                                    proc.log_sink.as_ref(),
                                    "warn",
                                    &plugin_id,
                                    &format!("[parse_error] {error}"),
                                );
                                let target_tx = {
                                    let mut state = proc.lock_pending();
                                    if let Some(id) = maybe_id {
                                        let tx = state.inflight.remove(&id);
                                        if tx.is_some() {
                                            state.resolved_ids.insert(id);
                                        }
                                        tx
                                    } else if state.inflight.len() == 1 {
                                        let only_id = match state.inflight.keys().next().copied() {
                                            Some(id) => Some(id),
                                            None => None,
                                        };
                                        match only_id {
                                            Some(id) => {
                                                let tx = state.inflight.remove(&id);
                                                if tx.is_some() {
                                                    state.resolved_ids.insert(id);
                                                }
                                                tx
                                            }
                                            None => None,
                                        }
                                    } else {
                                        None
                                    }
                                };
                                if let Some(tx) = target_tx {
                                    if tx.send(Err(error)).is_err() {
                                        tracing::debug!(
                                            module = "PLG",
                                            plugin_id = %plugin_id,
                                            "Caller dropped before parse failure delivery"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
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

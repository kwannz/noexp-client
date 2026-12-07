//! 职责：实现 `pi --mode rpc` 双向 stdio JSONL 传输层，统一处理命令/响应关联、归一化流式事件、零环回端口 `ctx.ui.editor` 桥接回调、RSS 采样与整棵进程树终止。
//! 边界与依赖：位于 `crates/drivers/src/pi`，依赖 `super::{frame, sandbox, error}`、`crate::process` 与 `kernel::pi`，不监听任何网络套接字。
//! 核心不变量/约束：后台读取协程绝不持有 `ConfinedPiSpawn` 的强引用（杜绝 `Arc` 环泄漏导致 `Drop` 无法杀进程树）；未注册或失败的桥接请求一律 fail-closed 拒绝工具执行。

use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::{mpsc, oneshot, Mutex};
use tokio::task::AbortHandle;

use kernel::pi::{
    BeforeToolCallDecision, PiBridgeEnvelope, PiBridgeOp, PiSessionEvent, PI_BRIDGE_TITLE_PREFIX,
};
use kernel::AppResult;

use super::error::PiError;
use super::frame::{encode_jsonl_record, LineFramer, MAX_PI_RECORD_BYTES};
use super::manifest::VerifiedPiBinary;
use super::sandbox::{spawn_confined, ConfinedPiSpawn, PiLaunchSpec};

/// Maximum trailing diagnostic `stderr` bytes retained per `pi` process (`64 KiB`).
pub const MAX_STDERR_TAIL_BYTES: usize = 64 * 1024;
const READ_BUF_BYTES: usize = 16 * 1024;

/// Boxed async callback answering `__noexp_bridge_v1__:<op>` requests over `pi` stdin/stdout.
pub type PiBridgeFuture = Pin<Box<dyn Future<Output = AppResult<Value>> + Send>>;
pub type PiBridgeHandler = Arc<dyn Fn(PiBridgeRequest) -> PiBridgeFuture + Send + Sync>;

/// Structured bridge request decoded from `extension_ui_request` (`method: "editor"`).
#[derive(Debug, Clone, PartialEq)]
pub struct PiBridgeRequest {
    pub id: String,
    pub op: PiBridgeOp,
    pub envelope: PiBridgeEnvelope,
}

/// Response record returned by `pi` for one correlated stdin command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PiRpcResponse {
    #[serde(default)]
    pub id: Option<String>,
    pub command: String,
    pub success: bool,
    #[serde(default)]
    pub data: Option<Value>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Outbound `extension_ui_response` written to `pi` stdin for dialog requests.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PiExtensionUiResponse {
    #[serde(rename = "type")]
    pub record_type: &'static str,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<bool>,
}

impl PiExtensionUiResponse {
    pub fn value(id: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            record_type: "extension_ui_response",
            id: id.into(),
            value: Some(value.into()),
            confirmed: None,
            cancelled: None,
        }
    }

    // integration-test-hook: crates/drivers/tests/pi_driver_tests.rs replies to confirm dialogs.
    pub fn confirmed(id: impl Into<String>, confirmed: bool) -> Self {
        Self {
            record_type: "extension_ui_response",
            id: id.into(),
            value: None,
            confirmed: Some(confirmed),
            cancelled: None,
        }
    }

    pub fn cancelled(id: impl Into<String>) -> Self {
        Self {
            record_type: "extension_ui_response",
            id: id.into(),
            value: None,
            confirmed: None,
            cancelled: Some(true),
        }
    }
}

/// Inbound event emitted by `pi` on stdout, carrying both normalized `PiSessionEvent` (when mapped) and raw JSON.
#[derive(Debug, Clone, PartialEq)]
pub struct PiRpcEvent {
    pub record_type: String,
    pub normalized: Option<PiSessionEvent>,
    pub raw: Value,
}

#[derive(Default)]
struct StderrRing {
    bytes: Vec<u8>,
}

impl StderrRing {
    fn push(&mut self, chunk: &[u8]) {
        if chunk.len() >= MAX_STDERR_TAIL_BYTES {
            let start = chunk.len() - MAX_STDERR_TAIL_BYTES;
            self.bytes.clear();
            self.bytes.extend_from_slice(&chunk[start..]);
            return;
        }
        let overflow = self
            .bytes
            .len()
            .saturating_add(chunk.len())
            .saturating_sub(MAX_STDERR_TAIL_BYTES);
        if overflow > 0 {
            self.bytes.drain(..overflow);
        }
        self.bytes.extend_from_slice(chunk);
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).trim().to_string()
    }
}

#[derive(Default)]
struct InflightTable {
    waiters: HashMap<String, oneshot::Sender<AppResult<PiRpcResponse>>>,
    terminal_error: Option<PiError>,
}

struct TransportShared {
    stdin: Mutex<Option<ChildStdin>>,
    inflight: StdMutex<InflightTable>,
    stderr_tail: StdMutex<StderrRing>,
    events_tx: mpsc::UnboundedSender<PiRpcEvent>,
    bridge_handler: RwLock<Option<PiBridgeHandler>>,
    auto_cancel_unhandled_dialogs: AtomicBool,
    alive: AtomicBool,
    next_id: AtomicU64,
}

impl TransportShared {
    fn stderr_snapshot(&self) -> String {
        match self.stderr_tail.lock() {
            Ok(g) => g.text(),
            Err(poisoned) => poisoned.into_inner().text(),
        }
    }

    fn fail_all(&self, err: PiError) {
        self.alive.store(false, Ordering::SeqCst);
        let drained = {
            let mut guard = match self.inflight.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            if guard.terminal_error.is_none() {
                guard.terminal_error = Some(err.clone());
            }
            std::mem::take(&mut guard.waiters)
        };
        for (_, tx) in drained {
            if tx.send(Err(err.clone().into())).is_err() {
                tracing::debug!(
                    module = "PI",
                    "RPC caller dropped before transport close notice"
                );
            }
        }
    }

    async fn write_record<T: Serialize>(&self, record: &T) -> AppResult<()> {
        let encoded = encode_jsonl_record(record, MAX_PI_RECORD_BYTES).map_err(PiError::from)?;
        let mut guard = self.stdin.lock().await;
        let stdin = guard.as_mut().ok_or_else(|| PiError::Transport {
            detail: "pi stdin is closed".to_string(),
        })?;
        stdin
            .write_all(&encoded)
            .await
            .map_err(|err| PiError::Transport {
                detail: format!("failed writing to pi stdin: {err}"),
            })?;
        stdin.flush().await.map_err(|err| PiError::Transport {
            detail: format!("failed flushing pi stdin: {err}"),
        })?;
        Ok(())
    }
}

/// Normalizes a raw `pi` v1.8.0 JSON event record into `kernel::pi::PiSessionEvent` when applicable.
pub fn normalize_pi_session_event(raw: &Value) -> Option<PiSessionEvent> {
    let record_type = raw.get("type")?.as_str()?;
    match record_type {
        "agent_start" => Some(PiSessionEvent::AgentStart),
        "turn_start" => Some(PiSessionEvent::TurnStart),
        "turn_end" => Some(PiSessionEvent::TurnEnd),
        "agent_end" => Some(PiSessionEvent::AgentEnd),
        "agent_settled" => Some(PiSessionEvent::AgentSettled),
        "message_update" => {
            let nested = raw.get("assistantMessageEvent")?;
            let sub_type = nested.get("type")?.as_str()?;
            match sub_type {
                "text_delta" => Some(PiSessionEvent::MessageDelta {
                    delta: nested.get("delta")?.as_str()?.to_string(),
                }),
                "thinking_delta" => Some(PiSessionEvent::ReasoningDelta {
                    delta: nested.get("delta")?.as_str()?.to_string(),
                }),
                _ => None,
            }
        }
        "tool_execution_update" => {
            let tool_call_id = raw
                .get("toolCallId")
                .or_else(|| raw.get("tool_call_id"))?
                .as_str()?
                .to_string();
            let partial_output = if let Some(s) = raw
                .get("partialOutput")
                .or_else(|| raw.get("partial_output"))
                .and_then(Value::as_str)
            {
                s.to_string()
            } else if let Some(blocks) = raw
                .get("partialResult")
                .and_then(|pr| pr.get("content"))
                .and_then(Value::as_array)
            {
                let mut joined = String::new();
                for block in blocks {
                    if let Some(t) = block.get("text").and_then(Value::as_str) {
                        joined.push_str(t);
                    }
                }
                joined
            } else {
                String::new()
            };
            Some(PiSessionEvent::ToolExecutionUpdate {
                tool_call_id,
                partial_output,
            })
        }
        "tool_execution_start" | "tool_execution_end" | "message_delta" | "reasoning_delta" => {
            serde_json::from_value::<PiSessionEvent>(raw.clone()).ok()
        }
        "extension_ui_request" => Some(PiSessionEvent::ExtensionUiRequest {
            id: raw.get("id")?.as_str()?.to_string(),
            method: raw.get("method")?.as_str()?.to_string(),
            title: raw
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            prefill: raw
                .get("prefill")
                .and_then(Value::as_str)
                .map(str::to_string),
        }),
        _ => None,
    }
}

fn is_dialog_ui_method(method: &str) -> bool {
    matches!(method, "select" | "confirm" | "input" | "editor")
}

fn fail_closed_bridge_response(
    id: String,
    op: Option<PiBridgeOp>,
    reason: String,
) -> PiExtensionUiResponse {
    match op {
        Some(PiBridgeOp::BeforeToolCall | PiBridgeOp::UserBash) => {
            let deny = BeforeToolCallDecision::deny(reason);
            let encoded = match serde_json::to_string(&deny) {
                Ok(s) => s,
                Err(_) => {
                    "{\"allow\":false,\"reason\":\"bridge serialization failure\"}".to_string()
                }
            };
            PiExtensionUiResponse::value(id, encoded)
        }
        _ => PiExtensionUiResponse::cancelled(id),
    }
}

async fn dispatch_bridge_request(shared: Arc<TransportShared>, record: Value) {
    let Some(id) = record.get("id").and_then(Value::as_str).map(str::to_string) else {
        tracing::warn!(
            module = "PI",
            "Ignoring extension_ui_request missing string id"
        );
        return;
    };
    let method = record.get("method").and_then(Value::as_str).unwrap_or("");
    let title = record.get("title").and_then(Value::as_str).unwrap_or("");

    if method == "editor" && title.starts_with(PI_BRIDGE_TITLE_PREFIX) {
        let parsed_op = PiBridgeOp::parse_editor_title(title);
        let Some(op) = parsed_op else {
            let reply = fail_closed_bridge_response(
                id,
                None,
                format!("unrecognized pi bridge op '{title}'"),
            );
            if let Err(err) = shared.write_record(&reply).await {
                tracing::warn!(module = "PI", error = %err, "Failed sending fail-closed bridge cancel");
            }
            return;
        };

        let raw_prefill = record
            .get("prefill")
            .and_then(Value::as_str)
            .unwrap_or("{}");
        let payload: Value = match serde_json::from_str(raw_prefill) {
            Ok(val) => val,
            Err(err) => {
                let reply = fail_closed_bridge_response(
                    id,
                    Some(op),
                    format!("invalid JSON bridge payload for '{op}': {err}"),
                );
                if let Err(write_err) = shared.write_record(&reply).await {
                    tracing::warn!(module = "PI", error = %write_err, "Failed sending fail-closed payload error");
                }
                return;
            }
        };

        let handler = match shared.bridge_handler.read() {
            Ok(g) => g.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        let Some(handler) = handler else {
            let reply = fail_closed_bridge_response(
                id,
                Some(op),
                format!("no bridge handler registered for '{op}'"),
            );
            if let Err(err) = shared.write_record(&reply).await {
                tracing::warn!(module = "PI", error = %err, "Failed sending fail-closed missing-handler reply");
            }
            return;
        };

        let req = PiBridgeRequest {
            id: id.clone(),
            op,
            envelope: PiBridgeEnvelope {
                title: title.to_string(),
                payload,
            },
        };
        let reply = match handler(req).await {
            Ok(val) => match serde_json::to_string(&val) {
                Ok(serialized) => PiExtensionUiResponse::value(id, serialized),
                Err(err) => fail_closed_bridge_response(
                    id,
                    Some(op),
                    format!("bridge response serialization failed: {err}"),
                ),
            },
            Err(err) => fail_closed_bridge_response(id, Some(op), err.detail().to_string()),
        };
        if let Err(err) = shared.write_record(&reply).await {
            tracing::debug!(module = "PI", error = %err, "Failed writing bridge response to pi stdin");
        }
        return;
    }

    // Non-bridge `extension_ui_request`: forward event, and auto-cancel dialogs if configured.
    let is_dialog = is_dialog_ui_method(method);
    let normalized = normalize_pi_session_event(&record);
    if shared
        .events_tx
        .send(PiRpcEvent {
            record_type: "extension_ui_request".to_string(),
            normalized,
            raw: record,
        })
        .is_err()
    {
        tracing::debug!(
            module = "PI",
            "Event receiver closed before UI notification"
        );
    }
    if is_dialog && shared.auto_cancel_unhandled_dialogs.load(Ordering::Relaxed) {
        let cancel = PiExtensionUiResponse::cancelled(id);
        if let Err(err) = shared.write_record(&cancel).await {
            tracing::debug!(module = "PI", error = %err, "Failed auto-cancelling unhandled dialog");
        }
    }
}

fn handle_stdout_record(shared: &Arc<TransportShared>, line: &str) -> Result<(), PiError> {
    let record: Value = serde_json::from_str(line).map_err(|err| PiError::Framing {
        detail: format!("invalid JSON on pi stdout: {err}"),
    })?;
    let Some(record_type) = record.get("type").and_then(Value::as_str) else {
        return Err(PiError::Protocol {
            detail: "pi stdout JSON record missing string 'type'".to_string(),
        });
    };

    if record_type == "response" {
        let parsed: PiRpcResponse =
            serde_json::from_value(record).map_err(|err| PiError::Protocol {
                detail: format!("malformed pi RPC response: {err}"),
            })?;
        let waiter = {
            let mut guard = match shared.inflight.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            if let Some(ref id) = parsed.id {
                guard.waiters.remove(id)
            } else if guard.waiters.len() == 1 {
                let single_key = guard.waiters.keys().next().cloned();
                single_key.and_then(|k| guard.waiters.remove(&k))
            } else {
                None
            }
        };
        if let Some(tx) = waiter {
            if tx.send(Ok(parsed)).is_err() {
                tracing::debug!(module = "PI", "RPC caller dropped before response arrived");
            }
        }
        return Ok(());
    }

    if record_type == "extension_ui_request" {
        let shared_clone = Arc::clone(shared);
        tokio::spawn(async move {
            dispatch_bridge_request(shared_clone, record).await;
        });
        return Ok(());
    }

    let normalized = normalize_pi_session_event(&record);
    let owned_type = record_type.to_string();
    if shared
        .events_tx
        .send(PiRpcEvent {
            record_type: owned_type,
            normalized,
            raw: record,
        })
        .is_err()
    {
        tracing::debug!(module = "PI", "Event stream receiver dropped");
    }
    Ok(())
}

fn spawn_stdout_reader(mut stdout: ChildStdout, shared: Arc<TransportShared>) -> AbortHandle {
    tokio::spawn(async move {
        let mut framer = LineFramer::new(MAX_PI_RECORD_BYTES);
        let mut buf = [0_u8; READ_BUF_BYTES];
        loop {
            match stdout.read(&mut buf).await {
                Ok(0) => {
                    if let Err(frame_err) = framer.finish() {
                        shared.fail_all(PiError::from(frame_err));
                    } else {
                        let stderr = shared.stderr_snapshot();
                        let detail = if stderr.is_empty() {
                            "pi stdout closed".to_string()
                        } else {
                            format!("pi stdout closed (stderr: {stderr})")
                        };
                        shared.fail_all(PiError::Transport { detail });
                    }
                    break;
                }
                Ok(n) => match framer.push(&buf[..n]) {
                    Ok(lines) => {
                        for line in lines {
                            if let Err(err) = handle_stdout_record(&shared, &line) {
                                shared.fail_all(err);
                                return;
                            }
                        }
                    }
                    Err(frame_err) => {
                        shared.fail_all(PiError::from(frame_err));
                        break;
                    }
                },
                Err(io_err) => {
                    shared.fail_all(PiError::Transport {
                        detail: format!("failed reading pi stdout: {io_err}"),
                    });
                    break;
                }
            }
        }
    })
    .abort_handle()
}

fn spawn_stderr_reader(mut stderr: ChildStderr, shared: Arc<TransportShared>) -> AbortHandle {
    tokio::spawn(async move {
        let mut buf = [0_u8; 4096];
        loop {
            match stderr.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut guard = match shared.stderr_tail.lock() {
                        Ok(g) => g,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                    guard.push(&buf[..n]);
                }
            }
        }
    })
    .abort_handle()
}

/// Live confined `pi --mode rpc` subprocess with strict LF framing, bridge callback dispatch, and tree-kill on drop.
pub struct PiProcess {
    pid: Option<u32>,
    verified_binary: VerifiedPiBinary,
    sandboxed: bool,
    argv: Vec<String>,
    shared: Arc<TransportShared>,
    events_rx: Mutex<mpsc::UnboundedReceiver<PiRpcEvent>>,
    spawn_guard: Mutex<Option<ConfinedPiSpawn>>,
    reader_aborts: Vec<AbortHandle>,
}

impl PiProcess {
    /// Spawns a confined `pi` subprocess and attaches continuous JSONL stdout/stderr readers.
    pub fn spawn(spec: &PiLaunchSpec, bridge_handler: Option<PiBridgeHandler>) -> AppResult<Self> {
        let mut confined = spawn_confined(spec)?;
        let pid = confined.child.id();
        let verified_binary = confined.verified_binary.clone();
        let sandboxed = confined.sandboxed;
        let argv = confined.argv.clone();

        let stdin = confined
            .child
            .take_stdin()
            .ok_or_else(|| PiError::Transport {
                detail: "confined pi spawned without piped stdin".to_string(),
            })?;
        let stdout = confined
            .child
            .take_stdout()
            .ok_or_else(|| PiError::Transport {
                detail: "confined pi spawned without piped stdout".to_string(),
            })?;
        let stderr = confined
            .child
            .take_stderr()
            .ok_or_else(|| PiError::Transport {
                detail: "confined pi spawned without piped stderr".to_string(),
            })?;

        let (events_tx, events_rx) = mpsc::unbounded_channel();
        let shared = Arc::new(TransportShared {
            stdin: Mutex::new(Some(stdin)),
            inflight: StdMutex::new(InflightTable::default()),
            stderr_tail: StdMutex::new(StderrRing::default()),
            events_tx,
            bridge_handler: RwLock::new(bridge_handler),
            auto_cancel_unhandled_dialogs: AtomicBool::new(true),
            alive: AtomicBool::new(true),
            next_id: AtomicU64::new(1),
        });

        let stdout_abort = spawn_stdout_reader(stdout, Arc::clone(&shared));
        let stderr_abort = spawn_stderr_reader(stderr, Arc::clone(&shared));

        Ok(Self {
            pid,
            verified_binary,
            sandboxed,
            argv,
            shared,
            events_rx: Mutex::new(events_rx),
            spawn_guard: Mutex::new(Some(confined)),
            reader_aborts: vec![stdout_abort, stderr_abort],
        })
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    // integration-test-hook: crates/drivers/tests/pi_driver_tests.rs inspects verified binary stamp.
    pub fn verified_binary(&self) -> &VerifiedPiBinary {
        &self.verified_binary
    }

    // integration-test-hook: crates/drivers/tests/pi_sandbox_tests.rs asserts OS sandbox activation.
    pub fn is_sandboxed(&self) -> bool {
        self.sandboxed
    }

    // integration-test-hook: crates/drivers/tests/pi_sandbox_tests.rs verifies mandatory confined CLI flags.
    pub fn argv(&self) -> &[String] {
        &self.argv
    }

    pub fn is_alive(&self) -> bool {
        self.shared.alive.load(Ordering::SeqCst)
    }

    // integration-test-hook: crates/drivers/tests/pi_driver_tests.rs reads diagnostic stderr tail.
    pub fn stderr_tail(&self) -> String {
        self.shared.stderr_snapshot()
    }

    /// Replaces or clears the active `ctx.ui.editor` bridge callback for the next turn.
    // integration-test-hook: crates/drivers/tests/pi_driver_tests.rs swaps per-turn bridge handlers.
    pub fn set_bridge_handler(&self, handler: Option<PiBridgeHandler>) {
        let mut guard = match self.shared.bridge_handler.write() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        *guard = handler;
    }

    // integration-test-hook: crates/drivers/tests/pi_driver_tests.rs exercises manual dialog replies.
    pub fn set_auto_cancel_unhandled_dialogs(&self, enabled: bool) {
        self.shared
            .auto_cancel_unhandled_dialogs
            .store(enabled, Ordering::Relaxed);
    }

    // integration-test-hook: crates/drivers/tests/pi_driver_tests.rs replies to non-bridge dialogs.
    pub async fn send_extension_ui_response(
        &self,
        response: &PiExtensionUiResponse,
    ) -> AppResult<()> {
        self.shared.write_record(response).await
    }

    /// Drains any buffered events left from an earlier turn before starting or parking a pooled session.
    pub async fn clear_buffered_events(&self) {
        let mut rx = self.events_rx.lock().await;
        while rx.try_recv().is_ok() {}
    }

    /// Receives the next inbound `PiRpcEvent` within `timeout`.
    // integration-test-hook: crates/drivers/tests/pi_driver_tests.rs streams normalized RPC events.
    pub async fn next_event(&self, timeout: Duration) -> AppResult<Option<PiRpcEvent>> {
        let mut rx = self.events_rx.lock().await;
        match tokio::time::timeout(timeout, rx.recv()).await {
            Ok(event) => Ok(event),
            Err(_) => Err(PiError::Transport {
                detail: format!(
                    "timed out after {}ms waiting for pi RPC event",
                    timeout.as_millis()
                ),
            }
            .into()),
        }
    }

    /// Sends one correlated JSONL command on `stdin` and awaits its matching `response`.
    pub async fn send_command(
        &self,
        command_type: &str,
        extra_fields: Value,
        timeout: Duration,
    ) -> AppResult<PiRpcResponse> {
        let req_id = format!(
            "rpc-{}",
            self.shared.next_id.fetch_add(1, Ordering::Relaxed)
        );
        let mut obj = Map::new();
        obj.insert("id".to_string(), Value::String(req_id.clone()));
        obj.insert("type".to_string(), Value::String(command_type.to_string()));
        if let Value::Object(fields) = extra_fields {
            for (k, v) in fields {
                if k != "id" && k != "type" {
                    obj.insert(k, v);
                }
            }
        }

        let (tx, rx) = oneshot::channel();
        {
            let mut guard = match self.shared.inflight.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            if let Some(ref err) = guard.terminal_error {
                return Err(err.clone().into());
            }
            guard.waiters.insert(req_id.clone(), tx);
        }

        if let Err(err) = self.shared.write_record(&Value::Object(obj)).await {
            let mut guard = match self.shared.inflight.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard.waiters.remove(&req_id);
            return Err(err);
        }

        let response = match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(res)) => res?,
            Ok(Err(_)) => {
                return Err(PiError::Transport {
                    detail: format!("pi exited before answering '{command_type}'"),
                }
                .into());
            }
            Err(_) => {
                let mut guard = match self.shared.inflight.lock() {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
                guard.waiters.remove(&req_id);
                return Err(PiError::Transport {
                    detail: format!(
                        "pi command '{command_type}' timed out after {}ms",
                        timeout.as_millis()
                    ),
                }
                .into());
            }
        };

        if !response.success {
            let detail = response
                .error
                .unwrap_or_else(|| format!("command '{command_type}' rejected by pi"));
            return Err(PiError::Protocol { detail }.into());
        }
        Ok(response)
    }

    // integration-test-hook: crates/drivers/tests/pi_pool_and_lock_tests.rs queries real pi v1.8.0 state.
    pub async fn get_state(&self, timeout: Duration) -> AppResult<Value> {
        let resp = self.send_command("get_state", json!({}), timeout).await?;
        Ok(resp.data.unwrap_or(Value::Null))
    }

    // integration-test-hook: crates/drivers/tests/pi_pool_and_lock_tests.rs disables pi auto-retry per ADR-018.
    pub async fn set_auto_retry(&self, enabled: bool, timeout: Duration) -> AppResult<()> {
        self.send_command("set_auto_retry", json!({ "enabled": enabled }), timeout)
            .await?;
        Ok(())
    }

    // integration-test-hook: crates/drivers/tests/pi_pool_and_lock_tests.rs configures auto-compaction.
    pub async fn set_auto_compaction(&self, enabled: bool, timeout: Duration) -> AppResult<()> {
        self.send_command(
            "set_auto_compaction",
            json!({ "enabled": enabled }),
            timeout,
        )
        .await?;
        Ok(())
    }

    // integration-test-hook: crates/drivers/tests/pi_driver_tests.rs dispatches prompt commands.
    pub async fn prompt(
        &self,
        message: &str,
        images: &[Value],
        streaming_behavior: Option<&str>,
        timeout: Duration,
    ) -> AppResult<Value> {
        let mut payload = Map::new();
        payload.insert("message".to_string(), Value::String(message.to_string()));
        if !images.is_empty() {
            payload.insert("images".to_string(), Value::Array(images.to_vec()));
        }
        if let Some(behavior) = streaming_behavior {
            payload.insert(
                "streamingBehavior".to_string(),
                Value::String(behavior.to_string()),
            );
        }
        let resp = self
            .send_command("prompt", Value::Object(payload), timeout)
            .await?;
        Ok(resp.data.unwrap_or(Value::Null))
    }

    // integration-test-hook: crates/drivers/tests/pi_driver_tests.rs tests switch_session RPC framing.
    pub async fn switch_session(&self, session_path: &Path, timeout: Duration) -> AppResult<Value> {
        let mut payload = json!({ "sessionPath": session_path.to_string_lossy() });
        if let Some(dir) = session_path.parent() {
            payload["sessionDir"] = Value::String(dir.to_string_lossy().into_owned());
        }
        let resp = self
            .send_command("switch_session", payload, timeout)
            .await?;
        Ok(resp.data.unwrap_or(Value::Null))
    }

    /// Samples current resident set size (RSS) in bytes via `/proc/<pid>/statm` (Linux) or `/bin/ps` (macOS/BSD).
    pub async fn read_rss_bytes(&self) -> Option<u64> {
        let pid = self.pid()?;
        read_process_rss_bytes(pid).await
    }

    /// Closes stdin for orderly shutdown within `grace`, then force-kills the whole process tree if still running.
    pub async fn shutdown_gracefully(&self, grace: Duration) {
        {
            let mut stdin_guard = self.shared.stdin.lock().await;
            drop(stdin_guard.take());
        }
        let mut spawn_guard = self.spawn_guard.lock().await;
        if let Some(ref mut confined) = *spawn_guard {
            let deadline = tokio::time::Instant::now() + grace;
            loop {
                match confined.child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) => {
                        if tokio::time::Instant::now() >= deadline {
                            confined.child.terminate().await;
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(15)).await;
                    }
                    Err(_) => {
                        confined.child.terminate().await;
                        break;
                    }
                }
            }
        }
        drop(spawn_guard.take());
        self.shared.fail_all(PiError::Transport {
            detail: "pi process shut down".to_string(),
        });
    }

    /// Sends best-effort `abort` within `abort_grace` and unconditionally kills the entire process group / job tree.
    // integration-test-hook: crates/drivers/tests/pi_sandbox_tests.rs verifies zero-orphan cancellation.
    pub async fn cancel_and_kill_tree(&self, abort_grace: Duration) {
        if abort_grace > Duration::ZERO && self.is_alive() {
            if let Err(err) = self.send_command("abort", json!({}), abort_grace).await {
                tracing::debug!(module = "PI", error = %err, "Best-effort pi abort elapsed before tree kill");
            }
        }
        {
            let mut stdin_guard = self.shared.stdin.lock().await;
            drop(stdin_guard.take());
        }
        let mut spawn_guard = self.spawn_guard.lock().await;
        if let Some(ref mut confined) = *spawn_guard {
            confined.child.terminate().await;
        }
        drop(spawn_guard.take());
        self.shared.fail_all(PiError::Transport {
            detail: "pi process cancelled".to_string(),
        });
    }
}

impl Drop for PiProcess {
    fn drop(&mut self) {
        self.shared.alive.store(false, Ordering::SeqCst);
        for handle in &self.reader_aborts {
            handle.abort();
        }
        // `spawn_guard` drops here, invoking `ManagedChild::drop` (tree kill) + `PiTempDirGuard::drop`.
    }
}

async fn read_process_rss_bytes(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let statm_path = format!("/proc/{pid}/statm");
        let raw = tokio::fs::read_to_string(statm_path).await.ok()?;
        let resident_pages: u64 = raw.split_whitespace().nth(1)?.parse().ok()?;
        return Some(resident_pages.saturating_mul(4096));
    }

    #[cfg(all(unix, not(target_os = "linux")))]
    {
        use crate::process::{ProcessSpec, RunLimits};
        let pid_arg = pid.to_string();
        let out = crate::process::output(
            ProcessSpec::new("/bin/ps").args(["-o", "rss=", "-p", &pid_arg]),
            RunLimits::new(Some(Duration::from_secs(2))),
        )
        .await
        .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let kib: u64 = text.trim().parse().ok()?;
        Some(kib.saturating_mul(1024))
    }

    #[cfg(not(unix))]
    {
        let _pid = pid;
        None
    }
}

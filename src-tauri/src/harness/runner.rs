use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::watch;
use uuid::Uuid;

use crate::browser::{BrowserDriver, MockBrowserDriver};
use crate::context::{
    estimate_tokens, offload_large_output, TreeEngine, DEFAULT_OFFLOAD_INLINE_CHARS,
};
use crate::error::{AppError, AppResult};
use crate::harness::guardrails::{assess_browser_actions, assess_ssh_command, ApprovalGate};
use crate::models::{
    find_model, ApprovalRequest, BrowserAction, BrowserSpaceState, BrowserSpaceStatus,
    GlobalConfig, HarnessPhase, MessageNode, MessageRole, ModelSpec, OffloadedRef,
    RetryMessageRequest, RunStartedResponse, ScenarioPreset, SendMessageRequest, SshStatus,
    TokenBudget, TokenUsage, DEFAULT_CONTEXT_WINDOW,
};
use crate::prompt::{compile_prompt_with_rag, CompiledMessage, CompiledPrompt};
use crate::ssh::{MockSshExecutor, SshManager};
use crate::storage::SqliteStore;

pub const EVENT_HARNESS_PHASE: &str = "harness:phase";
pub const EVENT_HARNESS_REASONING: &str = "harness:reasoning";
pub const EVENT_HARNESS_DELTA: &str = "harness:delta";
pub const EVENT_HARNESS_DONE: &str = "harness:done";
pub const EVENT_HARNESS_ERROR: &str = "harness:error";
pub const EVENT_HITL_APPROVAL_REQUIRED: &str = "hitl:approval_required";
pub const EVENT_HITL_APPROVAL_RESOLVED: &str = "hitl:approval_resolved";
pub const EVENT_BROWSER_SPACE_UPDATED: &str = "browser:space_updated";

pub const MAX_SELF_HEAL_RETRIES: u32 = 3;
pub const DEFAULT_LOOP_MAX_STEPS: u32 = 8;
pub const DEFAULT_LOOP_MAX_REPEAT_SIGNATURE: usize = 2;

const ANTHROPIC_VERSION: &str = "2023-06-01";
const APPROVAL_WAIT_TIMEOUT_SECS: u64 = 300;
const AUTO_COMPACT_UTILIZATION_THRESHOLD: f64 = 75.0;
const FALLBACK_INPUT_PRICE_PER_1K: f64 = 0.002;
const FALLBACK_OUTPUT_PRICE_PER_1K: f64 = 0.008;
const SPAWN_START_DEFER_MS: u64 = 15;
const OPEN_THINK_TAG: &str = "<think>";
const CLOSE_THINK_TAG: &str = "</think>";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessPhasePayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub phase: HarnessPhase,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessDeltaPayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub delta: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessDonePayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub usage: TokenUsage,
    pub balance_usd: f64,
    pub budget: TokenBudget,
    pub reasoning_duration_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessErrorPayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub message: String,
    pub retry_attempt: Option<u32>,
    pub terminal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitlApprovalResolvedPayload {
    pub request_id: String,
    pub approved: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HarnessEvent {
    Phase(HarnessPhasePayload),
    Reasoning(HarnessDeltaPayload),
    Delta(HarnessDeltaPayload),
    Done(HarnessDonePayload),
    Error(HarnessErrorPayload),
    ApprovalRequired(ApprovalRequest),
    ApprovalResolved(HitlApprovalResolvedPayload),
    BrowserSpaceUpdated(BrowserSpaceState),
}

impl HarnessEvent {
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::Phase(_) => EVENT_HARNESS_PHASE,
            Self::Reasoning(_) => EVENT_HARNESS_REASONING,
            Self::Delta(_) => EVENT_HARNESS_DELTA,
            Self::Done(_) => EVENT_HARNESS_DONE,
            Self::Error(_) => EVENT_HARNESS_ERROR,
            Self::ApprovalRequired(_) => EVENT_HITL_APPROVAL_REQUIRED,
            Self::ApprovalResolved(_) => EVENT_HITL_APPROVAL_RESOLVED,
            Self::BrowserSpaceUpdated(_) => EVENT_BROWSER_SPACE_UPDATED,
        }
    }

    pub fn payload_json(&self) -> AppResult<Value> {
        let value = match self {
            Self::Phase(p) => serde_json::to_value(p)?,
            Self::Reasoning(p) => serde_json::to_value(p)?,
            Self::Delta(p) => serde_json::to_value(p)?,
            Self::Done(p) => serde_json::to_value(p)?,
            Self::Error(p) => serde_json::to_value(p)?,
            Self::ApprovalRequired(p) => serde_json::to_value(p)?,
            Self::ApprovalResolved(p) => serde_json::to_value(p)?,
            Self::BrowserSpaceUpdated(p) => serde_json::to_value(p)?,
        };
        Ok(value)
    }
}

/// Sink abstraction decoupling `HarnessRunner` from Tauri's `AppHandle` so unit and
/// integration tests run headless while Tauri plugs in `app.emit(...)` in a few lines.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: HarnessEvent);
}

impl<F> EventSink for F
where
    F: Fn(HarnessEvent) + Send + Sync,
{
    fn emit(&self, event: HarnessEvent) {
        (self)(event);
    }
}

/// Deterministic circuit breaker preventing runaway agentic tool loops.
/// Triggers `AppError::LoopBroken` when total tool steps exceed `max_steps` or when
/// identical `(tool_name, normalized_args)` calls exceed `max_repeat_signature`.
#[derive(Debug, Clone)]
pub struct LoopGuard {
    pub max_steps: u32,
    pub max_repeat_signature: usize,
    pub step: u32,
    pub repeat_counts: HashMap<String, usize>,
}

impl Default for LoopGuard {
    fn default() -> Self {
        Self::new(DEFAULT_LOOP_MAX_STEPS, DEFAULT_LOOP_MAX_REPEAT_SIGNATURE)
    }
}

impl LoopGuard {
    pub fn new(max_steps: u32, max_repeat_signature: usize) -> Self {
        Self {
            max_steps: max_steps.max(1),
            max_repeat_signature: max_repeat_signature.max(1),
            step: 0,
            repeat_counts: HashMap::new(),
        }
    }

    pub fn record_step(&mut self, tool_name: &str, raw_args: &str) -> AppResult<()> {
        self.step = self.step.saturating_add(1);
        if self.step > self.max_steps {
            return Err(AppError::LoopBroken(format!(
                "Agentic tool loop exceeded max_steps ({})",
                self.max_steps
            )));
        }

        let normalized = normalize_tool_args(raw_args);
        let signature = format!("{}::{normalized}", tool_name.trim());
        let count = self.repeat_counts.entry(signature).or_insert(0);
        *count += 1;
        if *count > self.max_repeat_signature {
            return Err(AppError::LoopBroken(format!(
                "Detected repetitive tool loop for '{}' ({} identical invocations; limit {})",
                tool_name.trim(),
                *count,
                self.max_repeat_signature
            )));
        }
        Ok(())
    }
}

fn normalize_tool_args(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "{}".to_string();
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(val) => canonical_json(&val),
        Err(_) => trimmed.split_whitespace().collect::<Vec<_>>().join(" "),
    }
}

fn canonical_json(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<&String, &Value> = map.iter().collect();
            let entries: Vec<String> = sorted
                .into_iter()
                .map(|(k, v)| {
                    let key_json = serde_json::to_string(k).unwrap_or_else(|_| format!("\"{k}\""));
                    format!("{key_json}:{}", canonical_json(v))
                })
                .collect();
            format!("{{{}}}", entries.join(","))
        }
        Value::Array(arr) => {
            let items: Vec<String> = arr.iter().map(canonical_json).collect();
            format!("[{}]", items.join(","))
        }
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ParsedChunk {
    pub reasoning: String,
    pub content: String,
}

/// Incremental state-machine parser separating chain-of-thought reasoning from user-facing
/// output across arbitrary SSE chunk boundaries. Supports both inline `<think>...</think>`
/// tags and explicit provider reasoning fields (`reasoning_content` / `thinking_delta`).
#[derive(Debug, Default, Clone)]
pub struct ThinkStreamParser {
    in_think: bool,
    pending: String,
}

impl ThinkStreamParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_reasoning(&mut self, text: &str) -> ParsedChunk {
        ParsedChunk {
            reasoning: text.to_string(),
            content: String::new(),
        }
    }

    pub fn push_content(&mut self, chunk: &str) -> ParsedChunk {
        let mut out = ParsedChunk::default();
        if chunk.is_empty() {
            return out;
        }
        self.pending.push_str(chunk);

        loop {
            let target = if self.in_think {
                CLOSE_THINK_TAG
            } else {
                OPEN_THINK_TAG
            };

            if let Some(idx) = self.pending.find(target) {
                let before = &self.pending[..idx];
                if self.in_think {
                    out.reasoning.push_str(before);
                } else {
                    out.content.push_str(before);
                }
                self.pending.drain(..idx + target.len());
                self.in_think = !self.in_think;
                continue;
            }

            let keep_len = longest_tag_prefix_suffix(&self.pending, target);
            let flush_len = self.pending.len().saturating_sub(keep_len);
            if flush_len > 0 {
                let safe_slice = &self.pending[..flush_len];
                if self.in_think {
                    out.reasoning.push_str(safe_slice);
                } else {
                    out.content.push_str(safe_slice);
                }
                self.pending.drain(..flush_len);
            }
            break;
        }

        out
    }

    pub fn finish(&mut self) -> ParsedChunk {
        let mut out = ParsedChunk::default();
        if !self.pending.is_empty() {
            if self.in_think {
                out.reasoning.push_str(&self.pending);
            } else {
                out.content.push_str(&self.pending);
            }
            self.pending.clear();
        }
        out
    }
}

/// Returns the byte length of the longest proper prefix of `tag` that matches the tail of `buf`.
/// Because `tag` is pure ASCII, any matched length is guaranteed to be a valid UTF-8 boundary.
fn longest_tag_prefix_suffix(buf: &str, tag: &str) -> usize {
    let max_len = (tag.len().saturating_sub(1)).min(buf.len());
    for len in (1..=max_len).rev() {
        if buf.ends_with(&tag[..len]) {
            return len;
        }
    }
    0
}

#[derive(Debug, Default)]
struct ReasoningTimer {
    started_at: Option<Instant>,
    duration_ms: Option<u64>,
}

impl ReasoningTimer {
    fn on_reasoning_delta(&mut self) {
        if self.started_at.is_none() {
            self.started_at = Some(Instant::now());
        }
        self.duration_ms = None;
    }

    fn on_content_or_tool_after_reasoning(&mut self) {
        if let Some(start) = self.started_at {
            if self.duration_ms.is_none() {
                let elapsed = start.elapsed().as_millis().max(1) as u64;
                self.duration_ms = Some(elapsed);
            }
        }
    }

    fn finish(&mut self) -> Option<u64> {
        if let Some(ms) = self.duration_ms {
            return Some(ms);
        }
        self.started_at
            .map(|start| start.elapsed().as_millis().max(1) as u64)
    }
}

#[derive(Debug, Clone)]
pub struct PreparedRun {
    pub run_id: String,
    pub conversation_id: String,
    pub assistant_message_id: String,
    pub model_id: String,
    pub preset_id: Option<String>,
    pub enable_thinking: bool,
    pub enable_browser: bool,
    cancel_rx: watch::Receiver<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunOutcome {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub content: String,
    pub reasoning: Option<String>,
    pub reasoning_duration_ms: Option<u64>,
    pub cancelled: bool,
    pub usage: Option<TokenUsage>,
    pub balance_usd: f64,
}

#[derive(Debug, Default, Clone, Copy)]
struct GatewayReportedUsage {
    prompt_tokens: Option<u32>,
    completion_tokens: Option<u32>,
    total_tokens: Option<u32>,
}

impl GatewayReportedUsage {
    fn accumulate(&mut self, other: Self) {
        if let Some(p) = other.prompt_tokens {
            self.prompt_tokens = Some(self.prompt_tokens.unwrap_or(0).saturating_add(p));
        }
        if let Some(c) = other.completion_tokens {
            self.completion_tokens = Some(self.completion_tokens.unwrap_or(0).saturating_add(c));
        }
        if let Some(t) = other.total_tokens {
            self.total_tokens = Some(self.total_tokens.unwrap_or(0).saturating_add(t));
        }
    }
}

#[derive(Debug, Clone, Default)]
struct ToolCallRequest {
    id: String,
    name: String,
    arguments: String,
}

#[derive(Debug)]
struct StreamAttemptError {
    error: AppError,
    retryable: bool,
    partial_content: String,
    partial_reasoning: String,
}

#[derive(Debug)]
struct StreamAttemptOutput {
    content: String,
    reasoning: String,
    tool_calls: Vec<ToolCallRequest>,
    reported_usage: GatewayReportedUsage,
    cancelled: bool,
}

struct ActiveRunGuard {
    active_runs: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
    run_id: String,
}

impl Drop for ActiveRunGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.active_runs.lock() {
            guard.remove(&self.run_id);
        }
    }
}

struct TerminalTrackingSink {
    inner: Arc<dyn EventSink>,
    terminal_phase_emitted: AtomicBool,
    terminal_error_emitted: AtomicBool,
}

impl TerminalTrackingSink {
    fn new(inner: Arc<dyn EventSink>) -> Self {
        Self {
            inner,
            terminal_phase_emitted: AtomicBool::new(false),
            terminal_error_emitted: AtomicBool::new(false),
        }
    }

    fn terminal_phase_emitted(&self) -> bool {
        self.terminal_phase_emitted.load(Ordering::SeqCst)
    }

    fn terminal_error_emitted(&self) -> bool {
        self.terminal_error_emitted.load(Ordering::SeqCst)
    }
}

impl EventSink for TerminalTrackingSink {
    fn emit(&self, event: HarnessEvent) {
        match &event {
            HarnessEvent::Phase(payload)
                if matches!(
                    payload.phase,
                    HarnessPhase::Completed | HarnessPhase::Cancelled | HarnessPhase::Failed
                ) =>
            {
                self.terminal_phase_emitted.store(true, Ordering::SeqCst);
            }
            HarnessEvent::Error(payload) if payload.terminal => {
                self.terminal_error_emitted.store(true, Ordering::SeqCst);
            }
            _ => {}
        }
        self.inner.emit(event);
    }
}

struct RunIdentity {
    run_id: String,
    conversation_id: String,
    assistant_message_id: String,
}

fn emit_terminal_failure_if_missing(
    tracked_sink: &TerminalTrackingSink,
    identity: &RunIdentity,
    err: &AppError,
) {
    let err_msg = err.to_string();
    if !tracked_sink.terminal_error_emitted() {
        tracked_sink.emit(HarnessEvent::Error(HarnessErrorPayload {
            run_id: identity.run_id.clone(),
            conversation_id: identity.conversation_id.clone(),
            message_id: identity.assistant_message_id.clone(),
            message: err_msg.clone(),
            retry_attempt: None,
            terminal: true,
        }));
    }
    if !tracked_sink.terminal_phase_emitted() {
        tracked_sink.emit(HarnessEvent::Phase(HarnessPhasePayload {
            run_id: identity.run_id.clone(),
            conversation_id: identity.conversation_id.clone(),
            message_id: identity.assistant_message_id.clone(),
            phase: HarnessPhase::Failed,
            detail: Some(err_msg),
        }));
    }
}

#[derive(Clone)]
pub struct HarnessRunner {
    client: reqwest::Client,
    store: Arc<SqliteStore>,
    tree: Arc<TreeEngine>,
    browser: Arc<dyn BrowserDriver>,
    approvals: Arc<ApprovalGate>,
    ssh: Arc<SshManager>,
    active_runs: Arc<Mutex<HashMap<String, watch::Sender<bool>>>>,
}

impl HarnessRunner {
    pub fn new(store: Arc<SqliteStore>, tree: Arc<TreeEngine>) -> Self {
        let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
        let approvals = Arc::new(ApprovalGate::new());
        let ssh = Arc::new(SshManager::new(
            Arc::clone(&store),
            Arc::new(MockSshExecutor::new()),
        ));
        Self::with_tools(store, tree, browser, approvals, ssh)
    }

    pub fn with_client(
        client: reqwest::Client,
        store: Arc<SqliteStore>,
        tree: Arc<TreeEngine>,
    ) -> Self {
        let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
        let approvals = Arc::new(ApprovalGate::new());
        let ssh = Arc::new(SshManager::new(
            Arc::clone(&store),
            Arc::new(MockSshExecutor::new()),
        ));
        Self::with_client_and_tools(client, store, tree, browser, approvals, ssh)
    }

    pub fn with_tools(
        store: Arc<SqliteStore>,
        tree: Arc<TreeEngine>,
        browser: Arc<dyn BrowserDriver>,
        approvals: Arc<ApprovalGate>,
        ssh: Arc<SshManager>,
    ) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self::with_client_and_tools(client, store, tree, browser, approvals, ssh)
    }

    pub fn with_client_and_tools(
        client: reqwest::Client,
        store: Arc<SqliteStore>,
        tree: Arc<TreeEngine>,
        browser: Arc<dyn BrowserDriver>,
        approvals: Arc<ApprovalGate>,
        ssh: Arc<SshManager>,
    ) -> Self {
        Self {
            client,
            store,
            tree,
            browser,
            approvals,
            ssh,
            active_runs: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    /// Signals immediate cancellation for an in-flight run.
    pub fn cancel_run(&self, run_id: &str) -> bool {
        let Ok(guard) = self.active_runs.lock() else {
            return false;
        };
        if let Some(tx) = guard.get(run_id) {
            let _ = tx.send(true);
            true
        } else {
            false
        }
    }

    fn register_run(&self, run_id: &str) -> AppResult<watch::Receiver<bool>> {
        let (tx, rx) = watch::channel(false);
        let mut guard = self
            .active_runs
            .lock()
            .map_err(|e| AppError::Internal(format!("Active runs mutex poisoned: {e}")))?;
        guard.insert(run_id.to_string(), tx);
        Ok(rx)
    }

    /// Persists the user message + placeholder assistant node and registers the run so the
    /// caller can return `RunStartedResponse` immediately and drive `execute_run` asynchronously.
    pub fn prepare_send_message(
        &self,
        req: &SendMessageRequest,
    ) -> AppResult<(RunStartedResponse, PreparedRun)> {
        if req.content.trim().is_empty() && req.attachments.is_empty() {
            return Err(AppError::InvalidInput(
                "Message content or attachments must be provided".to_string(),
            ));
        }

        let conv = self.store.get_conversation(&req.conversation_id)?;
        let resolved_model = req
            .model
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| conv.active_model.clone());
        let resolved_preset = req.preset_id.clone().or_else(|| conv.preset_id.clone());

        let is_default_title = conv.title.trim().is_empty()
            || conv.title == "New Conversation"
            || conv.title == "New Chat";
        let auto_title = if conv.root_message_id.is_none() && is_default_title {
            derive_conversation_title(&req.content)
        } else {
            None
        };

        if auto_title.is_some()
            || resolved_model != conv.active_model
            || resolved_preset != conv.preset_id
        {
            let _ = self.store.update_conversation_meta(
                &req.conversation_id,
                auto_title.as_deref(),
                Some(&resolved_model),
                Some(resolved_preset.as_deref()),
                None,
            )?;
        }

        let effective_parent_id = match &req.parent_id {
            Some(pid) if !pid.trim().is_empty() => Some(pid.clone()),
            _ => {
                if conv.root_message_id.is_some() {
                    let active_path = self.tree.get_active_path(&req.conversation_id)?;
                    active_path.last().map(|node| node.id.clone())
                } else {
                    None
                }
            }
        };

        let user_node = self.tree.add_message_branch(
            &req.conversation_id,
            effective_parent_id,
            MessageRole::User,
            None,
            req.content.clone(),
            None,
            req.attachments.clone(),
            None,
        )?;

        let assistant_node = self.tree.add_message_branch(
            &req.conversation_id,
            Some(user_node.id.clone()),
            MessageRole::Assistant,
            Some(resolved_model.clone()),
            String::new(),
            None,
            Vec::new(),
            None,
        )?;

        let run_id = Uuid::new_v4().to_string();
        let cancel_rx = self.register_run(&run_id)?;

        let response = RunStartedResponse {
            run_id: run_id.clone(),
            user_message_id: Some(user_node.id),
            assistant_message_id: assistant_node.id.clone(),
        };
        let prepared = PreparedRun {
            run_id,
            conversation_id: req.conversation_id.clone(),
            assistant_message_id: assistant_node.id,
            model_id: resolved_model,
            preset_id: resolved_preset,
            enable_thinking: req.enable_thinking,
            enable_browser: req.enable_browser,
            cancel_rx,
        };
        Ok((response, prepared))
    }

    /// Creates a new sibling assistant branch under the target assistant message's parent
    /// (enabling `< 1/2 >` in-place model comparison) and registers the run.
    pub fn prepare_retry_message(
        &self,
        req: &RetryMessageRequest,
    ) -> AppResult<(RunStartedResponse, PreparedRun)> {
        let model_clean = req.model.trim();
        if model_clean.is_empty() {
            return Err(AppError::InvalidInput(
                "Retry model cannot be empty".to_string(),
            ));
        }

        let conv = self.store.get_conversation(&req.conversation_id)?;
        let target = self.store.get_message_node(&req.target_assistant_id)?;
        if target.conversation_id != req.conversation_id {
            return Err(AppError::InvalidInput(
                "Target assistant message does not belong to specified conversation".to_string(),
            ));
        }
        if target.role != MessageRole::Assistant {
            return Err(AppError::InvalidInput(
                "Target message for retry must be an assistant message".to_string(),
            ));
        }
        let parent_id = target.parent_id.ok_or_else(|| {
            AppError::InvalidInput("Target assistant message has no parent message".to_string())
        })?;

        if model_clean != conv.active_model {
            let _ = self.store.update_conversation_meta(
                &req.conversation_id,
                None,
                Some(model_clean),
                None,
                None,
            )?;
        }

        let sibling = self.tree.add_message_branch(
            &req.conversation_id,
            Some(parent_id),
            MessageRole::Assistant,
            Some(model_clean.to_string()),
            String::new(),
            None,
            Vec::new(),
            None,
        )?;

        let run_id = Uuid::new_v4().to_string();
        let cancel_rx = self.register_run(&run_id)?;

        let response = RunStartedResponse {
            run_id: run_id.clone(),
            user_message_id: None,
            assistant_message_id: sibling.id.clone(),
        };
        let prepared = PreparedRun {
            run_id,
            conversation_id: req.conversation_id.clone(),
            assistant_message_id: sibling.id,
            model_id: model_clean.to_string(),
            preset_id: conv.preset_id,
            enable_thinking: req.enable_thinking,
            enable_browser: req.enable_browser,
            cancel_rx,
        };
        Ok((response, prepared))
    }

    /// Spawns `send_message` execution on the Tokio runtime and returns `RunStartedResponse`
    /// immediately so Tauri IPC never blocks during streaming.
    pub fn spawn_send_message(
        &self,
        req: SendMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunStartedResponse> {
        let handle = tokio::runtime::Handle::try_current().map_err(|_| {
            AppError::Internal(
                "Tokio runtime is unavailable; spawn_send_message must be called inside an active Tokio runtime"
                    .to_string(),
            )
        })?;
        let (response, prepared) = self.prepare_send_message(&req)?;
        let runner = self.clone();
        handle.spawn(runner.run_spawned(prepared, sink));
        Ok(response)
    }

    /// Spawns `retry_message_with_model` execution on the Tokio runtime and returns immediately.
    pub fn spawn_retry_message(
        &self,
        req: RetryMessageRequest,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunStartedResponse> {
        let handle = tokio::runtime::Handle::try_current().map_err(|_| {
            AppError::Internal(
                "Tokio runtime is unavailable; spawn_retry_message must be called inside an active Tokio runtime"
                    .to_string(),
            )
        })?;
        let (response, prepared) = self.prepare_retry_message(&req)?;
        let runner = self.clone();
        handle.spawn(runner.run_spawned(prepared, sink));
        Ok(response)
    }

    async fn run_guarded_inner(
        &self,
        prepared: PreparedRun,
        sink: Arc<dyn EventSink>,
    ) -> (
        AppResult<RunOutcome>,
        Arc<TerminalTrackingSink>,
        RunIdentity,
        ActiveRunGuard,
    ) {
        let identity = RunIdentity {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            assistant_message_id: prepared.assistant_message_id.clone(),
        };
        let guard = ActiveRunGuard {
            active_runs: Arc::clone(&self.active_runs),
            run_id: identity.run_id.clone(),
        };
        let tracked_sink = Arc::new(TerminalTrackingSink::new(sink));
        let sink_trait: Arc<dyn EventSink> = tracked_sink.clone();
        let result = self.execute_run_inner(prepared, sink_trait).await;
        (result, tracked_sink, identity, guard)
    }

    /// Runs a background spawned execution whose outcome is delivered entirely through `sink`.
    /// Defers execution briefly so the IPC caller receives `RunStartedResponse` before any
    /// fast-fail error emits terminal events on another Tokio worker thread.
    async fn run_spawned(self, prepared: PreparedRun, sink: Arc<dyn EventSink>) {
        tokio::time::sleep(Duration::from_millis(SPAWN_START_DEFER_MS)).await;
        let (result, tracked_sink, identity, _guard) =
            self.run_guarded_inner(prepared, sink).await;
        if let Err(err) = result {
            emit_terminal_failure_if_missing(&tracked_sink, &identity, &err);
        }
    }

    /// Executes the full Harness state machine for a prepared run:
    /// `CompilingPrompt -> [Streaming -> ExecutingTool -> AwaitingApproval]* -> Completed | Cancelled | Failed`.
    ///
    /// Invariant (R-01 / H1): every error path is guaranteed to emit a terminal `Error` and
    /// `HarnessPhase::Failed` event if no terminal phase has been emitted yet, so callers never
    /// remain stuck in a generating state.
    pub async fn execute_run(
        &self,
        prepared: PreparedRun,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunOutcome> {
        let (result, tracked_sink, identity, _guard) =
            self.run_guarded_inner(prepared, sink).await;
        if let Err(ref err) = result {
            emit_terminal_failure_if_missing(&tracked_sink, &identity, err);
        }
        result
    }

    async fn execute_run_inner(
        &self,
        mut prepared: PreparedRun,
        sink: Arc<dyn EventSink>,
    ) -> AppResult<RunOutcome> {
        emit_phase(
            sink.as_ref(),
            &prepared,
            HarnessPhase::CompilingPrompt,
            Some("Compiling 4-layer prompt and context budget".to_string()),
        );

        let config = self.store.get_config()?;
        let preset = match prepared.preset_id.as_deref() {
            Some(pid) => self.store.get_preset(pid)?,
            None => None,
        };

        // Auto-compact conversation history when active context utilization reaches >= 75%.
        let mut tree_view = self.tree.get_tree_view(&prepared.conversation_id)?;
        let initial_history =
            slice_history_before_assistant(&tree_view.active_path, &prepared.assistant_message_id);
        if tree_view.budget.utilization_pct >= AUTO_COMPACT_UTILIZATION_THRESHOLD
            && initial_history.iter().filter(|n| !n.muted_from_context).count() > 2
        {
            if let Ok(compacted) = self.tree.compact_conversation(&prepared.conversation_id) {
                tree_view = compacted;
            }
        }

        let conversation = self.store.get_conversation(&prepared.conversation_id)?;
        let history_nodes =
            slice_history_before_assistant(&tree_view.active_path, &prepared.assistant_message_id);
        let model_spec = find_model(&prepared.model_id)
            .unwrap_or_else(|| synthesize_model_spec(&prepared.model_id, None, None, None));
        let context_window = if model_spec.context_window > 0 {
            model_spec.context_window
        } else {
            DEFAULT_CONTEXT_WINDOW
        };
        let offloaded_refs_count = self.store.count_offloaded_refs().unwrap_or(0);

        let compiled = compile_prompt_with_rag(
            &config,
            preset.as_ref(),
            conversation.rolling_summary.as_deref(),
            &history_nodes,
            &[],
            offloaded_refs_count,
            context_window,
            prepared.enable_thinking,
            prepared.enable_browser,
        );

        if *prepared.cancel_rx.borrow() {
            return self.finalize_cancelled(&prepared, "", "", None, sink.as_ref());
        }

        if config.api_key.trim().is_empty() {
            let err = AppError::Gateway(
                "Gateway API key is not configured. Please add your API key in Settings."
                    .to_string(),
            );
            emit_error(sink.as_ref(), &prepared, &err.to_string(), None, true);
            emit_phase(
                sink.as_ref(),
                &prepared,
                HarnessPhase::Failed,
                Some(err.to_string()),
            );
            return Err(err);
        }

        let max_retries = config.max_self_heal_retries.min(MAX_SELF_HEAL_RETRIES);
        let is_claude = should_use_native_claude_api(
            &config.gateway_base_url,
            Some(&model_spec),
            &prepared.model_id,
        );
        let browser_tool_enabled = is_browser_tool_enabled(preset.as_ref(), prepared.enable_browser);
        let ssh_tool_enabled = self
            .ssh
            .list_profiles()
            .unwrap_or_default()
            .iter()
            .any(|p| matches!(p.status, SshStatus::Connected | SshStatus::Readonly));
        let has_offloaded_refs = offloaded_refs_count > 0;

        let openai_tools =
            build_openai_tools(browser_tool_enabled, ssh_tool_enabled, has_offloaded_refs);
        let claude_tools =
            build_claude_tools(browser_tool_enabled, ssh_tool_enabled, has_offloaded_refs);

        let mut openai_messages = build_initial_openai_messages(&compiled);
        let (claude_system, mut claude_messages) = build_initial_claude_messages(&compiled);

        let mut loop_guard = LoopGuard::default();
        let mut total_content = String::new();
        let mut total_reasoning = String::new();
        let mut total_reported_usage = GatewayReportedUsage::default();
        let mut reasoning_timer = ReasoningTimer::default();

        loop {
            let turn_output = self
                .stream_turn_with_retry(
                    is_claude,
                    &config,
                    &openai_messages,
                    &openai_tools,
                    &claude_system,
                    &claude_messages,
                    &claude_tools,
                    max_retries,
                    &mut prepared,
                    &mut reasoning_timer,
                    sink.as_ref(),
                )
                .await;

            let output = match turn_output {
                Ok(out) => out,
                Err((err, partial_content, partial_reasoning)) => {
                    let combined_content = combine_turn_text(&total_content, &partial_content);
                    let combined_reasoning =
                        combine_turn_text(&total_reasoning, &partial_reasoning);
                    if !combined_content.is_empty() || !combined_reasoning.is_empty() {
                        let reasoning_opt = (!combined_reasoning.is_empty())
                            .then_some(combined_reasoning.as_str());
                        let _ = self.store.update_message_content_and_usage(
                            &prepared.assistant_message_id,
                            &combined_content,
                            reasoning_opt,
                            None,
                        );
                    }
                    return Err(err);
                }
            };

            total_reported_usage.accumulate(output.reported_usage);
            if !output.reasoning.is_empty() {
                total_reasoning.push_str(&output.reasoning);
            }
            if !output.content.is_empty() {
                total_content.push_str(&output.content);
            }

            if output.cancelled {
                let dur = reasoning_timer.finish();
                return self.finalize_cancelled(
                    &prepared,
                    &total_content,
                    &total_reasoning,
                    dur,
                    sink.as_ref(),
                );
            }

            if output.tool_calls.is_empty() {
                let dur = reasoning_timer.finish();
                return self.finalize_completed(
                    &prepared,
                    &compiled,
                    Some(&model_spec),
                    total_content,
                    total_reasoning,
                    dur,
                    total_reported_usage,
                    sink.as_ref(),
                );
            }

            reasoning_timer.on_content_or_tool_after_reasoning();

            // Record assistant tool-call turn in provider message history.
            if is_claude {
                let mut assistant_blocks: Vec<Value> = Vec::new();
                if !output.content.is_empty() {
                    assistant_blocks.push(json!({
                        "type": "text",
                        "text": output.content,
                    }));
                }
                for tc in &output.tool_calls {
                    let input_val: Value =
                        serde_json::from_str(&tc.arguments).unwrap_or_else(|_| json!({}));
                    assistant_blocks.push(json!({
                        "type": "tool_use",
                        "id": tc.id,
                        "name": tc.name,
                        "input": input_val,
                    }));
                }
                claude_messages.push(json!({
                    "role": "assistant",
                    "content": assistant_blocks,
                }));
            } else {
                let tc_json: Vec<Value> = output
                    .tool_calls
                    .iter()
                    .map(|tc| {
                        json!({
                            "id": tc.id,
                            "type": "function",
                            "function": {
                                "name": tc.name,
                                "arguments": tc.arguments,
                            }
                        })
                    })
                    .collect();
                let content_val = if output.content.is_empty() {
                    Value::Null
                } else {
                    Value::String(output.content.clone())
                };
                openai_messages.push(json!({
                    "role": "assistant",
                    "content": content_val,
                    "tool_calls": tc_json,
                }));
            }

            let mut claude_tool_results: Vec<Value> = Vec::new();

            for tc in &output.tool_calls {
                if *prepared.cancel_rx.borrow() {
                    let dur = reasoning_timer.finish();
                    return self.finalize_cancelled(
                        &prepared,
                        &total_content,
                        &total_reasoning,
                        dur,
                        sink.as_ref(),
                    );
                }

                if let Err(loop_err) = loop_guard.record_step(&tc.name, &tc.arguments) {
                    emit_error(sink.as_ref(), &prepared, &loop_err.to_string(), None, true);
                    emit_phase(
                        sink.as_ref(),
                        &prepared,
                        HarnessPhase::Failed,
                        Some(loop_err.to_string()),
                    );
                    return Err(loop_err);
                }

                emit_phase(
                    sink.as_ref(),
                    &prepared,
                    HarnessPhase::ExecutingTool,
                    Some(format!("Executing tool {}", tc.name)),
                );

                let exec_res = self
                    .execute_agent_tool(tc, &mut prepared, sink.as_ref())
                    .await;

                let tool_text = match exec_res {
                    Ok(ToolExecOutcome::Cancelled) => {
                        let dur = reasoning_timer.finish();
                        return self.finalize_cancelled(
                            &prepared,
                            &total_content,
                            &total_reasoning,
                            dur,
                            sink.as_ref(),
                        );
                    }
                    Ok(ToolExecOutcome::Output(raw)) => {
                        self.maybe_offload_tool_output(&tc.name, raw)?
                    }
                    Err(err @ AppError::ApprovalRejected(_)) => {
                        emit_error(sink.as_ref(), &prepared, &err.to_string(), None, true);
                        emit_phase(
                            sink.as_ref(),
                            &prepared,
                            HarnessPhase::Failed,
                            Some(err.to_string()),
                        );
                        return Err(err);
                    }
                    Err(err) => {
                        format!("Tool '{}' failed: {}", tc.name, err)
                    }
                };

                if is_claude {
                    claude_tool_results.push(json!({
                        "type": "tool_result",
                        "tool_use_id": tc.id,
                        "content": tool_text,
                    }));
                } else {
                    openai_messages.push(json!({
                        "role": "tool",
                        "tool_call_id": tc.id,
                        "content": tool_text,
                    }));
                }
            }

            if is_claude {
                claude_messages.push(json!({
                    "role": "user",
                    "content": claude_tool_results,
                }));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn stream_turn_with_retry(
        &self,
        is_claude: bool,
        config: &GlobalConfig,
        openai_messages: &[Value],
        openai_tools: &[Value],
        claude_system: &str,
        claude_messages: &[Value],
        claude_tools: &[Value],
        max_retries: u32,
        prepared: &mut PreparedRun,
        reasoning_timer: &mut ReasoningTimer,
        sink: &dyn EventSink,
    ) -> Result<StreamAttemptOutput, (AppError, String, String)> {
        for attempt in 0..=max_retries {
            if *prepared.cancel_rx.borrow() {
                return Ok(StreamAttemptOutput {
                    content: String::new(),
                    reasoning: String::new(),
                    tool_calls: Vec::new(),
                    reported_usage: GatewayReportedUsage::default(),
                    cancelled: true,
                });
            }

            let detail = if attempt == 0 {
                format!("Streaming from {}", prepared.model_id)
            } else {
                format!(
                    "Streaming from {} (retry {attempt}/{max_retries})",
                    prepared.model_id
                )
            };
            emit_phase(sink, prepared, HarnessPhase::Streaming, Some(detail));

            let attempt_result = if is_claude {
                self.stream_claude(
                    config,
                    claude_system,
                    claude_messages,
                    claude_tools,
                    prepared,
                    reasoning_timer,
                    sink,
                )
                .await
            } else {
                self.stream_openai(
                    config,
                    openai_messages,
                    openai_tools,
                    prepared,
                    reasoning_timer,
                    sink,
                )
                .await
            };

            match attempt_result {
                Ok(output) => return Ok(output),
                Err(attempt_err) => {
                    if attempt_err.retryable && attempt < max_retries {
                        let next_attempt = attempt + 1;
                        emit_phase(
                            sink,
                            prepared,
                            HarnessPhase::SelfHealing,
                            Some(format!(
                                "Transient gateway error ({}); retrying {next_attempt}/{max_retries}",
                                attempt_err.error
                            )),
                        );
                        emit_error(
                            sink,
                            prepared,
                            &attempt_err.error.to_string(),
                            Some(next_attempt),
                            false,
                        );

                        let backoff = Duration::from_millis(50 * u64::from(next_attempt));
                        tokio::select! {
                            biased;
                            _ = prepared.cancel_rx.changed() => {
                                if *prepared.cancel_rx.borrow() {
                                    return Ok(StreamAttemptOutput {
                                        content: attempt_err.partial_content,
                                        reasoning: attempt_err.partial_reasoning,
                                        tool_calls: Vec::new(),
                                        reported_usage: GatewayReportedUsage::default(),
                                        cancelled: true,
                                    });
                                }
                            }
                            _ = tokio::time::sleep(backoff) => {}
                        }
                        continue;
                    }

                    let retry_opt = if attempt > 0 { Some(attempt) } else { None };
                    emit_error(
                        sink,
                        prepared,
                        &attempt_err.error.to_string(),
                        retry_opt,
                        true,
                    );
                    emit_phase(
                        sink,
                        prepared,
                        HarnessPhase::Failed,
                        Some(attempt_err.error.to_string()),
                    );
                    return Err((
                        attempt_err.error,
                        attempt_err.partial_content,
                        attempt_err.partial_reasoning,
                    ));
                }
            }
        }

        let fallback_err = AppError::Gateway("Retry loop terminated unexpectedly".to_string());
        emit_error(sink, prepared, &fallback_err.to_string(), None, true);
        emit_phase(
            sink,
            prepared,
            HarnessPhase::Failed,
            Some(fallback_err.to_string()),
        );
        Err((fallback_err, String::new(), String::new()))
    }

    async fn execute_agent_tool(
        &self,
        tc: &ToolCallRequest,
        prepared: &mut PreparedRun,
        sink: &dyn EventSink,
    ) -> AppResult<ToolExecOutcome> {
        match tc.name.as_str() {
            "ego_browser_run" => self.run_browser_tool(tc, prepared, sink).await,
            "ssh_exec" => self.run_ssh_tool(tc, prepared, sink).await,
            "fetch_ref" => self.run_fetch_ref_tool(tc),
            other => Ok(ToolExecOutcome::Output(format!(
                "Unknown tool '{other}'. Available tools: ego_browser_run, ssh_exec, fetch_ref."
            ))),
        }
    }

    async fn run_browser_tool(
        &self,
        tc: &ToolCallRequest,
        prepared: &mut PreparedRun,
        sink: &dyn EventSink,
    ) -> AppResult<ToolExecOutcome> {
        #[derive(Deserialize)]
        struct BrowserToolArgs {
            #[serde(default, alias = "spaceId")]
            space_id: Option<String>,
            actions: Vec<BrowserAction>,
            #[serde(default, alias = "taskDoneCleanup")]
            task_done_cleanup: bool,
        }

        let args: BrowserToolArgs = serde_json::from_str(&tc.arguments).map_err(|e| {
            AppError::InvalidInput(format!("Invalid ego_browser_run arguments: {e}"))
        })?;

        let existing_spaces = self.browser.list_spaces().await.unwrap_or_default();
        let (space_id, current_url) = match args.space_id.as_deref().filter(|s| !s.trim().is_empty())
        {
            Some(id) => {
                if let Some(found) = existing_spaces.iter().find(|s| s.space_id == id) {
                    (found.space_id.clone(), Some(found.url.clone()))
                } else {
                    let allocated = self
                        .browser
                        .allocate_space(Some(prepared.conversation_id.clone()))
                        .await?;
                    sink.emit(HarnessEvent::BrowserSpaceUpdated(allocated.clone()));
                    (allocated.space_id, Some(allocated.url))
                }
            }
            None => {
                if let Some(existing) = existing_spaces
                    .iter()
                    .find(|s| s.conversation_id.as_deref() == Some(prepared.conversation_id.as_str()))
                {
                    (existing.space_id.clone(), Some(existing.url.clone()))
                } else {
                    let allocated = self
                        .browser
                        .allocate_space(Some(prepared.conversation_id.clone()))
                        .await?;
                    sink.emit(HarnessEvent::BrowserSpaceUpdated(allocated.clone()));
                    (allocated.space_id, Some(allocated.url))
                }
            }
        };

        if let Some(finding) = assess_browser_actions(&args.actions, current_url.as_deref(), None) {
            let _ = self
                .browser
                .set_space_status(&space_id, BrowserSpaceStatus::AwaitingApproval)
                .await;
            self.emit_space_state(&space_id, sink).await;

            emit_phase(
                sink,
                prepared,
                HarnessPhase::AwaitingApproval,
                Some(finding.summary.clone()),
            );

            let approval_req =
                finding.into_approval_request(prepared.conversation_id.clone(), Some(space_id.clone()));
            let req_id = approval_req.request_id.clone();
            let (registered, rx) = self.approvals.request_approval(approval_req);
            sink.emit(HarnessEvent::ApprovalRequired(registered));

            let decision_outcome =
                await_approval_or_cancel(rx, &mut prepared.cancel_rx, Duration::from_secs(APPROVAL_WAIT_TIMEOUT_SECS))
                    .await;

            match decision_outcome {
                ApprovalOutcome::Cancelled => {
                    let _ = self.approvals.cancel_pending(&req_id);
                    let _ = self
                        .browser
                        .set_space_status(&space_id, BrowserSpaceStatus::Idle)
                        .await;
                    self.emit_space_state(&space_id, sink).await;
                    return Ok(ToolExecOutcome::Cancelled);
                }
                ApprovalOutcome::Approved(note) => {
                    sink.emit(HarnessEvent::ApprovalResolved(HitlApprovalResolvedPayload {
                        request_id: req_id,
                        approved: true,
                        note,
                    }));
                }
                ApprovalOutcome::Rejected(err, note) => {
                    sink.emit(HarnessEvent::ApprovalResolved(HitlApprovalResolvedPayload {
                        request_id: req_id,
                        approved: false,
                        note,
                    }));
                    let _ = self
                        .browser
                        .set_space_status(&space_id, BrowserSpaceStatus::Idle)
                        .await;
                    self.emit_space_state(&space_id, sink).await;
                    return Err(err);
                }
            }

            emit_phase(
                sink,
                prepared,
                HarnessPhase::ExecutingTool,
                Some("Approval granted; executing ego_browser_run".to_string()),
            );
        }

        let exec_res = self
            .browser
            .execute_compound_actions(&space_id, &args.actions, args.task_done_cleanup)
            .await?;
        self.emit_space_state(&space_id, sink).await;

        let payload = json!({
            "spaceId": exec_res.space_id,
            "url": exec_res.url,
            "title": exec_res.title,
            "cleanedUp": exec_res.cleaned_up,
            "stepLogs": exec_res.step_logs,
            "semanticSnapshot": exec_res.semantic_snapshot,
        });
        Ok(ToolExecOutcome::Output(serde_json::to_string(&payload)?))
    }

    async fn run_ssh_tool(
        &self,
        tc: &ToolCallRequest,
        prepared: &mut PreparedRun,
        sink: &dyn EventSink,
    ) -> AppResult<ToolExecOutcome> {
        #[derive(Deserialize)]
        struct SshToolArgs {
            #[serde(alias = "profileId")]
            profile_id: String,
            command: String,
        }

        let args: SshToolArgs = serde_json::from_str(&tc.arguments)
            .map_err(|e| AppError::InvalidInput(format!("Invalid ssh_exec arguments: {e}")))?;

        let profile = self.ssh.get_profile(&args.profile_id)?;
        if let Some(finding) =
            assess_ssh_command(&profile.host, &args.command, profile.read_only_mode)
        {
            emit_phase(
                sink,
                prepared,
                HarnessPhase::AwaitingApproval,
                Some(finding.summary.clone()),
            );

            let approval_req =
                finding.into_approval_request(prepared.conversation_id.clone(), None);
            let req_id = approval_req.request_id.clone();
            let (registered, rx) = self.approvals.request_approval(approval_req);
            sink.emit(HarnessEvent::ApprovalRequired(registered));

            let decision_outcome = await_approval_or_cancel(
                rx,
                &mut prepared.cancel_rx,
                Duration::from_secs(APPROVAL_WAIT_TIMEOUT_SECS),
            )
            .await;

            match decision_outcome {
                ApprovalOutcome::Cancelled => {
                    let _ = self.approvals.cancel_pending(&req_id);
                    return Ok(ToolExecOutcome::Cancelled);
                }
                ApprovalOutcome::Approved(note) => {
                    sink.emit(HarnessEvent::ApprovalResolved(HitlApprovalResolvedPayload {
                        request_id: req_id,
                        approved: true,
                        note,
                    }));
                }
                ApprovalOutcome::Rejected(err, note) => {
                    sink.emit(HarnessEvent::ApprovalResolved(HitlApprovalResolvedPayload {
                        request_id: req_id,
                        approved: false,
                        note,
                    }));
                    return Err(err);
                }
            }

            emit_phase(
                sink,
                prepared,
                HarnessPhase::ExecutingTool,
                Some(format!("Approval granted; executing ssh_exec on {}", profile.host)),
            );
        }

        let exec_res = self
            .ssh
            .execute_command(&profile.id, &args.command, DEFAULT_OFFLOAD_INLINE_CHARS)
            .await?;

        let payload = json!({
            "profileId": exec_res.profile_id,
            "host": exec_res.host,
            "command": exec_res.command,
            "exitCode": exec_res.exit_code,
            "stdout": exec_res.stdout,
            "stderr": exec_res.stderr,
            "offloadedRefId": exec_res.offloaded_ref_id,
            "durationMs": exec_res.duration_ms,
        });
        Ok(ToolExecOutcome::Output(serde_json::to_string(&payload)?))
    }

    fn run_fetch_ref_tool(&self, tc: &ToolCallRequest) -> AppResult<ToolExecOutcome> {
        #[derive(Deserialize)]
        struct FetchRefArgs {
            #[serde(alias = "refId")]
            ref_id: String,
        }

        let args: FetchRefArgs = serde_json::from_str(&tc.arguments)
            .map_err(|e| AppError::InvalidInput(format!("Invalid fetch_ref arguments: {e}")))?;

        let entry = self.store.get_offloaded_ref(args.ref_id.trim())?;
        let payload = json!({
            "refId": entry.ref_id,
            "source": entry.source,
            "totalChars": entry.total_chars,
            "content": entry.content,
        });
        Ok(ToolExecOutcome::Output(serde_json::to_string(&payload)?))
    }

    fn maybe_offload_tool_output(&self, tool_name: &str, raw: String) -> AppResult<String> {
        // Do not re-offload fetch_ref results (caller explicitly asked for full content).
        if tool_name == "fetch_ref" {
            return Ok(raw);
        }
        let short_id: String = Uuid::new_v4().to_string().chars().take(8).collect();
        let ref_id = format!("ref_tool_{short_id}");
        let (inline_text, was_offloaded) =
            offload_large_output(&ref_id, &raw, DEFAULT_OFFLOAD_INLINE_CHARS);
        if !was_offloaded {
            return Ok(raw);
        }

        let preview: String = inline_text.chars().take(240).collect();
        let entry = OffloadedRef {
            ref_id,
            source: format!("tool:{tool_name}"),
            preview,
            content: raw.clone(),
            total_chars: raw.chars().count(),
            created_at: Utc::now().to_rfc3339(),
        };
        let _ = self.store.save_offloaded_ref(&entry)?;
        Ok(inline_text)
    }

    async fn emit_space_state(&self, space_id: &str, sink: &dyn EventSink) {
        if let Ok(spaces) = self.browser.list_spaces().await {
            if let Some(space) = spaces.into_iter().find(|s| s.space_id == space_id) {
                sink.emit(HarnessEvent::BrowserSpaceUpdated(space));
            }
        }
    }

    fn finalize_cancelled(
        &self,
        prepared: &PreparedRun,
        partial_content: &str,
        partial_reasoning: &str,
        reasoning_duration_ms: Option<u64>,
        sink: &dyn EventSink,
    ) -> AppResult<RunOutcome> {
        let reasoning_opt = (!partial_reasoning.is_empty()).then_some(partial_reasoning);
        let _ = self.store.update_message_content_and_usage(
            &prepared.assistant_message_id,
            partial_content,
            reasoning_opt,
            None,
        )?;
        if reasoning_duration_ms.is_some() {
            let _ = self.store.update_message_reasoning_duration(
                &prepared.assistant_message_id,
                reasoning_duration_ms,
            )?;
        }
        let balance_usd = self.store.get_config()?.balance_usd;
        emit_phase(
            sink,
            prepared,
            HarnessPhase::Cancelled,
            Some("Generation cancelled by user".to_string()),
        );
        Ok(RunOutcome {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            content: partial_content.to_string(),
            reasoning: reasoning_opt.map(ToString::to_string),
            reasoning_duration_ms,
            cancelled: true,
            usage: None,
            balance_usd,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn finalize_completed(
        &self,
        prepared: &PreparedRun,
        compiled: &CompiledPrompt,
        model_spec: Option<&ModelSpec>,
        content: String,
        reasoning: String,
        reasoning_duration_ms: Option<u64>,
        reported_usage: GatewayReportedUsage,
        sink: &dyn EventSink,
    ) -> AppResult<RunOutcome> {
        let usage = compute_token_usage(
            compiled.budget.total_context_tokens,
            &content,
            &reasoning,
            reported_usage,
            model_spec,
        );
        let reasoning_opt = (!reasoning.is_empty()).then_some(reasoning.as_str());

        let _ = self.store.update_message_content_and_usage(
            &prepared.assistant_message_id,
            &content,
            reasoning_opt,
            Some(&usage),
        )?;
        if reasoning_duration_ms.is_some() {
            let _ = self.store.update_message_reasoning_duration(
                &prepared.assistant_message_id,
                reasoning_duration_ms,
            )?;
        }
        let balance_usd = self.store.deduct_balance(usage.cost_usd)?;
        let budget = self.tree.get_token_budget(&prepared.conversation_id)?;

        emit_phase(sink, prepared, HarnessPhase::Completed, None);
        sink.emit(HarnessEvent::Done(HarnessDonePayload {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            usage: usage.clone(),
            balance_usd,
            budget,
            reasoning_duration_ms,
        }));

        Ok(RunOutcome {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            content,
            reasoning: reasoning_opt.map(ToString::to_string),
            reasoning_duration_ms,
            cancelled: false,
            usage: Some(usage),
            balance_usd,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn stream_openai(
        &self,
        config: &GlobalConfig,
        messages: &[Value],
        tools: &[Value],
        prepared: &mut PreparedRun,
        reasoning_timer: &mut ReasoningTimer,
        sink: &dyn EventSink,
    ) -> Result<StreamAttemptOutput, StreamAttemptError> {
        let url = resolve_openai_chat_url(&config.gateway_base_url);
        let mut body = json!({
            "model": prepared.model_id,
            "stream": true,
            "stream_options": { "include_usage": true },
            "messages": messages,
        });
        if !tools.is_empty() {
            if let Some(obj) = body.as_object_mut() {
                obj.insert("tools".to_string(), Value::Array(tools.to_vec()));
            }
        }

        let response = match self
            .send_gateway_request(
                self.client
                    .post(&url)
                    .bearer_auth(config.api_key.trim())
                    .header("Accept", "text/event-stream")
                    .json(&body),
                &mut prepared.cancel_rx,
            )
            .await
        {
            Ok(resp) => resp,
            Err(first_err) if is_stream_options_rejection(&first_err.error) => {
                if let Some(obj) = body.as_object_mut() {
                    obj.remove("stream_options");
                }
                self.send_gateway_request(
                    self.client
                        .post(&url)
                        .bearer_auth(config.api_key.trim())
                        .header("Accept", "text/event-stream")
                        .json(&body),
                    &mut prepared.cancel_rx,
                )
                .await?
            }
            Err(err) => return Err(err),
        };

        let Some(response) = response else {
            return Ok(StreamAttemptOutput {
                content: String::new(),
                reasoning: String::new(),
                tool_calls: Vec::new(),
                reported_usage: GatewayReportedUsage::default(),
                cancelled: true,
            });
        };

        let mut parser = ThinkStreamParser::new();
        let mut content_buf = String::new();
        let mut reasoning_buf = String::new();
        let mut tool_calls_map: BTreeMap<usize, ToolCallRequest> = BTreeMap::new();
        let mut reported_usage = GatewayReportedUsage::default();
        let mut byte_buf: Vec<u8> = Vec::new();
        let mut byte_stream = response.bytes_stream();
        let mut cancelled = false;
        let mut saw_done = false;
        let mut saw_sse_data = false;
        let mut non_sse_body = String::new();

        loop {
            let next_item = tokio::select! {
                biased;
                _ = prepared.cancel_rx.changed() => {
                    if *prepared.cancel_rx.borrow() {
                        cancelled = true;
                        break;
                    }
                    continue;
                }
                chunk = byte_stream.next() => chunk,
            };

            let Some(chunk_res) = next_item else {
                break;
            };
            let bytes = chunk_res.map_err(|e| StreamAttemptError {
                error: AppError::Gateway(format!("OpenAI SSE stream read error: {e}")),
                retryable: true,
                partial_content: content_buf.clone(),
                partial_reasoning: reasoning_buf.clone(),
            })?;
            byte_buf.extend_from_slice(&bytes);

            while let Some(newline_pos) = byte_buf.iter().position(|&b| b == b'\n') {
                let raw_line: Vec<u8> = byte_buf.drain(..=newline_pos).collect();
                let line = String::from_utf8_lossy(&raw_line);
                let trimmed = line.trim();
                if trimmed.starts_with("data:") {
                    saw_sse_data = true;
                } else if !trimmed.is_empty()
                    && !trimmed.starts_with(':')
                    && !trimmed.starts_with("event:")
                    && !trimmed.starts_with("id:")
                    && !trimmed.starts_with("retry:")
                    && non_sse_body.len() < 4_096
                {
                    non_sse_body.push_str(trimmed);
                }
                if let Some(done) = process_openai_sse_line(
                    trimmed,
                    &mut parser,
                    &mut content_buf,
                    &mut reasoning_buf,
                    &mut tool_calls_map,
                    &mut reported_usage,
                    reasoning_timer,
                    prepared,
                    sink,
                )
                .map_err(|err| StreamAttemptError {
                    error: err,
                    retryable: true,
                    partial_content: content_buf.clone(),
                    partial_reasoning: reasoning_buf.clone(),
                })? {
                    if done {
                        saw_done = true;
                        break;
                    }
                }
            }
            if saw_done {
                break;
            }
        }

        if !cancelled && !saw_done && !byte_buf.is_empty() {
            let trailing = String::from_utf8_lossy(&byte_buf);
            let trimmed = trailing.trim();
            if trimmed.starts_with("data:") {
                saw_sse_data = true;
            } else if !trimmed.is_empty()
                && !trimmed.starts_with(':')
                && !trimmed.starts_with("event:")
                && !trimmed.starts_with("id:")
                && !trimmed.starts_with("retry:")
                && non_sse_body.len() < 4_096
            {
                non_sse_body.push_str(trimmed);
            }
            let _ = process_openai_sse_line(
                trimmed,
                &mut parser,
                &mut content_buf,
                &mut reasoning_buf,
                &mut tool_calls_map,
                &mut reported_usage,
                reasoning_timer,
                prepared,
                sink,
            )
            .map_err(|err| StreamAttemptError {
                error: err,
                retryable: true,
                partial_content: content_buf.clone(),
                partial_reasoning: reasoning_buf.clone(),
            })?;
        }

        if !cancelled && !saw_done && !saw_sse_data && content_buf.is_empty() {
            let raw_trimmed = non_sse_body.trim();
            if raw_trimmed.starts_with('{') {
                if let Ok(json_val) = serde_json::from_str::<Value>(raw_trimmed) {
                    if let Some(err_msg) = json_val
                        .pointer("/error/message")
                        .and_then(Value::as_str)
                        .or_else(|| json_val.get("error").and_then(Value::as_str))
                    {
                        return Err(StreamAttemptError {
                            error: AppError::Gateway(format!("Gateway error: {err_msg}")),
                            retryable: false,
                            partial_content: String::new(),
                            partial_reasoning: String::new(),
                        });
                    }
                    // Gracefully handle gateways that ignore `stream: true` and return standard JSON.
                    if let Some(usage_obj) = json_val.get("usage").and_then(Value::as_object) {
                        if let Some(p) = usage_obj.get("prompt_tokens").and_then(Value::as_u64) {
                            reported_usage.prompt_tokens = Some(p as u32);
                        }
                        if let Some(c) = usage_obj.get("completion_tokens").and_then(Value::as_u64) {
                            reported_usage.completion_tokens = Some(c as u32);
                        }
                        if let Some(t) = usage_obj.get("total_tokens").and_then(Value::as_u64) {
                            reported_usage.total_tokens = Some(t as u32);
                        }
                    }
                    if let Some(msg) = json_val.pointer("/choices/0/message") {
                        if let Some(r) = msg
                            .get("reasoning_content")
                            .and_then(Value::as_str)
                            .or_else(|| msg.get("reasoning").and_then(Value::as_str))
                        {
                            let parsed = parser.push_reasoning(r);
                            emit_parsed_chunk(
                                parsed,
                                &mut content_buf,
                                &mut reasoning_buf,
                                reasoning_timer,
                                prepared,
                                sink,
                            );
                        }
                        if let Some(c) = msg.get("content").and_then(Value::as_str) {
                            let parsed = parser.push_content(c);
                            emit_parsed_chunk(
                                parsed,
                                &mut content_buf,
                                &mut reasoning_buf,
                                reasoning_timer,
                                prepared,
                                sink,
                            );
                        }
                    }
                }
            }
        }

        let flushed = parser.finish();
        emit_parsed_chunk(
            flushed,
            &mut content_buf,
            &mut reasoning_buf,
            reasoning_timer,
            prepared,
            sink,
        );

        let tool_calls: Vec<ToolCallRequest> = tool_calls_map
            .into_values()
            .filter(|tc| !tc.name.trim().is_empty())
            .map(|mut tc| {
                if tc.id.trim().is_empty() {
                    tc.id = format!("call_{}", Uuid::new_v4());
                }
                tc
            })
            .collect();

        Ok(StreamAttemptOutput {
            content: content_buf,
            reasoning: reasoning_buf,
            tool_calls,
            reported_usage,
            cancelled,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn stream_claude(
        &self,
        config: &GlobalConfig,
        system_prompt: &str,
        messages: &[Value],
        tools: &[Value],
        prepared: &mut PreparedRun,
        reasoning_timer: &mut ReasoningTimer,
        sink: &dyn EventSink,
    ) -> Result<StreamAttemptOutput, StreamAttemptError> {
        let url = resolve_claude_messages_url(&config.gateway_base_url);

        let mut body = json!({
            "model": prepared.model_id,
            "max_tokens": if prepared.enable_thinking { 8192 } else { 4096 },
            "stream": true,
            "system": system_prompt,
            "messages": messages,
        });
        if let Some(obj) = body.as_object_mut() {
            if prepared.enable_thinking {
                obj.insert(
                    "thinking".to_string(),
                    json!({ "type": "enabled", "budget_tokens": 2048 }),
                );
            }
            if !tools.is_empty() {
                obj.insert("tools".to_string(), Value::Array(tools.to_vec()));
            }
        }

        let response = self
            .send_gateway_request(
                self.client
                    .post(&url)
                    .header("x-api-key", config.api_key.trim())
                    .header("anthropic-version", ANTHROPIC_VERSION)
                    .header("Accept", "text/event-stream")
                    .json(&body),
                &mut prepared.cancel_rx,
            )
            .await?;

        let Some(response) = response else {
            return Ok(StreamAttemptOutput {
                content: String::new(),
                reasoning: String::new(),
                tool_calls: Vec::new(),
                reported_usage: GatewayReportedUsage::default(),
                cancelled: true,
            });
        };

        let mut parser = ThinkStreamParser::new();
        let mut content_buf = String::new();
        let mut reasoning_buf = String::new();
        let mut tool_calls_map: BTreeMap<usize, ToolCallRequest> = BTreeMap::new();
        let mut reported_usage = GatewayReportedUsage::default();
        let mut byte_buf: Vec<u8> = Vec::new();
        let mut byte_stream = response.bytes_stream();
        let mut cancelled = false;
        let mut saw_stop = false;

        loop {
            let next_item = tokio::select! {
                biased;
                _ = prepared.cancel_rx.changed() => {
                    if *prepared.cancel_rx.borrow() {
                        cancelled = true;
                        break;
                    }
                    continue;
                }
                chunk = byte_stream.next() => chunk,
            };

            let Some(chunk_res) = next_item else {
                break;
            };
            let bytes = chunk_res.map_err(|e| StreamAttemptError {
                error: AppError::Gateway(format!("Claude SSE stream read error: {e}")),
                retryable: true,
                partial_content: content_buf.clone(),
                partial_reasoning: reasoning_buf.clone(),
            })?;
            byte_buf.extend_from_slice(&bytes);

            while let Some(newline_pos) = byte_buf.iter().position(|&b| b == b'\n') {
                let raw_line: Vec<u8> = byte_buf.drain(..=newline_pos).collect();
                let line = String::from_utf8_lossy(&raw_line);
                if let Some(done) = process_claude_sse_line(
                    line.trim(),
                    &mut parser,
                    &mut content_buf,
                    &mut reasoning_buf,
                    &mut tool_calls_map,
                    &mut reported_usage,
                    reasoning_timer,
                    prepared,
                    sink,
                )
                .map_err(|err| StreamAttemptError {
                    error: err,
                    retryable: true,
                    partial_content: content_buf.clone(),
                    partial_reasoning: reasoning_buf.clone(),
                })? {
                    if done {
                        saw_stop = true;
                        break;
                    }
                }
            }
            if saw_stop {
                break;
            }
        }

        if !cancelled && !saw_stop && !byte_buf.is_empty() {
            let trailing = String::from_utf8_lossy(&byte_buf);
            let _ = process_claude_sse_line(
                trailing.trim(),
                &mut parser,
                &mut content_buf,
                &mut reasoning_buf,
                &mut tool_calls_map,
                &mut reported_usage,
                reasoning_timer,
                prepared,
                sink,
            )
            .map_err(|err| StreamAttemptError {
                error: err,
                retryable: true,
                partial_content: content_buf.clone(),
                partial_reasoning: reasoning_buf.clone(),
            })?;
        }

        let flushed = parser.finish();
        emit_parsed_chunk(
            flushed,
            &mut content_buf,
            &mut reasoning_buf,
            reasoning_timer,
            prepared,
            sink,
        );

        let tool_calls: Vec<ToolCallRequest> = tool_calls_map
            .into_values()
            .filter(|tc| !tc.name.trim().is_empty())
            .map(|mut tc| {
                if tc.id.trim().is_empty() {
                    tc.id = format!("toolu_{}", Uuid::new_v4());
                }
                tc
            })
            .collect();

        Ok(StreamAttemptOutput {
            content: content_buf,
            reasoning: reasoning_buf,
            tool_calls,
            reported_usage,
            cancelled,
        })
    }

    async fn send_gateway_request(
        &self,
        req: reqwest::RequestBuilder,
        cancel_rx: &mut watch::Receiver<bool>,
    ) -> Result<Option<reqwest::Response>, StreamAttemptError> {
        if *cancel_rx.borrow() {
            return Ok(None);
        }
        let send_fut = req.send();
        tokio::pin!(send_fut);

        let send_result = loop {
            tokio::select! {
                biased;
                changed = cancel_rx.changed() => {
                    if changed.is_ok() && *cancel_rx.borrow() {
                        return Ok(None);
                    }
                    if changed.is_err() {
                        break send_fut.await;
                    }
                }
                res = &mut send_fut => break res,
            }
        };

        let response = send_result.map_err(|e| StreamAttemptError {
            error: AppError::Gateway(format!("Gateway request failed: {e}")),
            retryable: true,
            partial_content: String::new(),
            partial_reasoning: String::new(),
        })?;

        let status = response.status();
        if !status.is_success() {
            let status_code = status.as_u16();
            let body_text = response.text().await.unwrap_or_default();
            let retryable = matches!(status_code, 408 | 429 | 500..=599);
            let snippet: String = body_text.trim().chars().take(240).collect();
            let detail = if snippet.is_empty() {
                format!("Gateway returned HTTP {status_code}")
            } else {
                format!("Gateway returned HTTP {status_code}: {snippet}")
            };
            return Err(StreamAttemptError {
                error: AppError::Gateway(detail),
                retryable,
                partial_content: String::new(),
                partial_reasoning: String::new(),
            });
        }

        Ok(Some(response))
    }
}

enum ToolExecOutcome {
    Output(String),
    Cancelled,
}

enum ApprovalOutcome {
    Approved(Option<String>),
    Rejected(AppError, Option<String>),
    Cancelled,
}

async fn await_approval_or_cancel(
    rx: tokio::sync::oneshot::Receiver<crate::harness::guardrails::ApprovalDecision>,
    cancel_rx: &mut watch::Receiver<bool>,
    timeout: Duration,
) -> ApprovalOutcome {
    if *cancel_rx.borrow() {
        return ApprovalOutcome::Cancelled;
    }

    let sleep = tokio::time::sleep(timeout);
    tokio::pin!(sleep);
    tokio::pin!(rx);

    loop {
        tokio::select! {
            biased;
            changed = cancel_rx.changed() => {
                if changed.is_ok() && *cancel_rx.borrow() {
                    return ApprovalOutcome::Cancelled;
                }
                if changed.is_err() {
                    // Sender dropped; continue waiting for approval or timeout.
                    match tokio::time::timeout(timeout, &mut rx).await {
                        Ok(Ok(decision)) if decision.approved => {
                            return ApprovalOutcome::Approved(decision.note);
                        }
                        Ok(Ok(decision)) => {
                            let reason = decision
                                .note
                                .clone()
                                .filter(|n| !n.trim().is_empty())
                                .unwrap_or_else(|| "Rejected by user".to_string());
                            return ApprovalOutcome::Rejected(
                                AppError::ApprovalRejected(format!(
                                    "Approval request {} rejected: {reason}",
                                    decision.request_id
                                )),
                                decision.note,
                            );
                        }
                        Ok(Err(_)) => {
                            return ApprovalOutcome::Rejected(
                                AppError::ApprovalRejected(
                                    "Approval request cancelled before a decision was received"
                                        .to_string(),
                                ),
                                None,
                            );
                        }
                        Err(_) => {
                            return ApprovalOutcome::Rejected(
                                AppError::ApprovalRejected(format!(
                                    "Approval timed out after {}s without human decision",
                                    timeout.as_secs()
                                )),
                                None,
                            );
                        }
                    }
                }
            }
            res = &mut rx => {
                return match res {
                    Ok(decision) if decision.approved => ApprovalOutcome::Approved(decision.note),
                    Ok(decision) => {
                        let reason = decision
                            .note
                            .clone()
                            .filter(|n| !n.trim().is_empty())
                            .unwrap_or_else(|| "Rejected by user".to_string());
                        ApprovalOutcome::Rejected(
                            AppError::ApprovalRejected(format!(
                                "Approval request {} rejected: {reason}",
                                decision.request_id
                            )),
                            decision.note,
                        )
                    }
                    Err(_) => ApprovalOutcome::Rejected(
                        AppError::ApprovalRejected(
                            "Approval request cancelled before a decision was received".to_string(),
                        ),
                        None,
                    ),
                };
            }
            () = &mut sleep => {
                return ApprovalOutcome::Rejected(
                    AppError::ApprovalRejected(format!(
                        "Approval timed out after {}s without human decision",
                        timeout.as_secs()
                    )),
                    None,
                );
            }
        }
    }
}

fn is_browser_tool_enabled(preset: Option<&ScenarioPreset>, enable_browser: bool) -> bool {
    if enable_browser {
        return true;
    }
    preset.is_some_and(|p| {
        p.enabled_tools
            .iter()
            .any(|t| t == "ego_lite_browser" || t == "ego_browser")
    })
}

fn build_openai_tools(
    enable_browser: bool,
    enable_ssh: bool,
    has_offloaded_refs: bool,
) -> Vec<Value> {
    let mut tools = Vec::new();
    if enable_browser {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "ego_browser_run",
                "description": "Execute a compound batch of actions inside an isolated ego lite browser Space (navigate -> wait -> fill -> click -> snapshot).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "space_id": { "type": "string", "description": "Optional existing Space ID; allocated automatically if omitted." },
                        "actions": {
                            "type": "array",
                            "items": { "type": "object" },
                            "description": "Ordered BrowserAction pipeline."
                        },
                        "task_done_cleanup": { "type": "boolean", "description": "Set true on final step to burn-clean cached snapshot/screenshot." }
                    },
                    "required": ["actions"]
                }
            }
        }));
    }
    if enable_ssh {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "ssh_exec",
                "description": "Execute a shell command on a configured SSH host profile. Always inspect with read-only diagnostics before any mutating command; high-risk or read-only-violating commands require HITL approval.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "profile_id": { "type": "string", "description": "Target SSH profile ID (e.g. prod-app-01)." },
                        "command": { "type": "string", "description": "Shell command to execute remotely." }
                    },
                    "required": ["profile_id", "command"]
                }
            }
        }));
    }
    if enable_browser || enable_ssh || has_offloaded_refs {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "fetch_ref",
                "description": "Retrieve the full raw payload of an offloaded large tool or SSH output by ref_id.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "ref_id": { "type": "string", "description": "Offloaded reference ID (e.g. ref_ssh_... or ref_tool_...)." }
                    },
                    "required": ["ref_id"]
                }
            }
        }));
    }
    tools
}

fn build_claude_tools(
    enable_browser: bool,
    enable_ssh: bool,
    has_offloaded_refs: bool,
) -> Vec<Value> {
    let mut tools = Vec::new();
    if enable_browser {
        tools.push(json!({
            "name": "ego_browser_run",
            "description": "Execute a compound batch of actions inside an isolated ego lite browser Space (navigate -> wait -> fill -> click -> snapshot).",
            "input_schema": {
                "type": "object",
                "properties": {
                    "space_id": { "type": "string" },
                    "actions": { "type": "array", "items": { "type": "object" } },
                    "task_done_cleanup": { "type": "boolean" }
                },
                "required": ["actions"]
            }
        }));
    }
    if enable_ssh {
        tools.push(json!({
            "name": "ssh_exec",
            "description": "Execute a shell command on a configured SSH host profile. Inspect with read-only diagnostics first; high-risk or read-only-violating commands require HITL approval.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "profile_id": { "type": "string" },
                    "command": { "type": "string" }
                },
                "required": ["profile_id", "command"]
            }
        }));
    }
    if enable_browser || enable_ssh || has_offloaded_refs {
        tools.push(json!({
            "name": "fetch_ref",
            "description": "Retrieve the full raw payload of an offloaded large tool or SSH output by ref_id.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "ref_id": { "type": "string" }
                },
                "required": ["ref_id"]
            }
        }));
    }
    tools
}

fn parse_data_url(data_url: &str) -> Option<(String, String)> {
    let stripped = data_url.trim().strip_prefix("data:")?;
    let (meta, data) = stripped.split_once(";base64,")?;
    let media_type = meta.trim();
    let payload = data.trim();
    if media_type.is_empty() || payload.is_empty() {
        return None;
    }
    Some((media_type.to_string(), payload.to_string()))
}

fn build_openai_message_content(msg: &CompiledMessage) -> Value {
    let image_urls: Vec<&str> = msg
        .attachments
        .iter()
        .filter(|att| att.kind == "image" && att.data_url_or_path.trim().starts_with("data:"))
        .map(|att| att.data_url_or_path.trim())
        .collect();

    if image_urls.is_empty() {
        return Value::String(msg.content.clone());
    }

    let mut parts: Vec<Value> = Vec::with_capacity(image_urls.len() + 1);
    if !msg.content.is_empty() {
        parts.push(json!({
            "type": "text",
            "text": msg.content,
        }));
    }
    for url in image_urls {
        parts.push(json!({
            "type": "image_url",
            "image_url": { "url": url },
        }));
    }
    Value::Array(parts)
}

fn build_claude_message_content(msg: &CompiledMessage) -> Value {
    let parsed_images: Vec<(String, String)> = msg
        .attachments
        .iter()
        .filter(|att| att.kind == "image")
        .filter_map(|att| parse_data_url(&att.data_url_or_path))
        .collect();

    if parsed_images.is_empty() {
        return Value::String(msg.content.clone());
    }

    let mut blocks: Vec<Value> = Vec::with_capacity(parsed_images.len() + 1);
    if !msg.content.is_empty() {
        blocks.push(json!({
            "type": "text",
            "text": msg.content,
        }));
    }
    for (media_type, data) in parsed_images {
        blocks.push(json!({
            "type": "image",
            "source": {
                "type": "base64",
                "media_type": media_type,
                "data": data,
            }
        }));
    }
    Value::Array(blocks)
}

fn build_initial_openai_messages(compiled: &CompiledPrompt) -> Vec<Value> {
    let mut messages = Vec::with_capacity(compiled.messages.len() + 1);
    messages.push(json!({
        "role": "system",
        "content": compiled.system_prompt,
    }));
    for msg in &compiled.messages {
        messages.push(json!({
            "role": msg.role,
            "content": build_openai_message_content(msg),
        }));
    }
    messages
}

fn build_initial_claude_messages(compiled: &CompiledPrompt) -> (String, Vec<Value>) {
    let mut system_parts = vec![compiled.system_prompt.clone()];
    let mut claude_messages: Vec<Value> = Vec::new();
    for msg in &compiled.messages {
        match msg.role.as_str() {
            "system" => system_parts.push(msg.content.clone()),
            "assistant" => claude_messages.push(json!({
                "role": "assistant",
                "content": build_claude_message_content(msg),
            })),
            "tool" => claude_messages.push(json!({
                "role": "user",
                "content": format!("[Tool Result]\n{}", msg.content),
            })),
            _ => claude_messages.push(json!({
                "role": "user",
                "content": build_claude_message_content(msg),
            })),
        }
    }
    (system_parts.join("\n\n"), claude_messages)
}

#[allow(clippy::too_many_arguments)]
fn process_openai_sse_line(
    line: &str,
    parser: &mut ThinkStreamParser,
    content_buf: &mut String,
    reasoning_buf: &mut String,
    tool_calls_map: &mut BTreeMap<usize, ToolCallRequest>,
    reported_usage: &mut GatewayReportedUsage,
    reasoning_timer: &mut ReasoningTimer,
    prepared: &PreparedRun,
    sink: &dyn EventSink,
) -> AppResult<Option<bool>> {
    if line.is_empty() || line.starts_with(':') {
        return Ok(None);
    }
    let Some(data) = line.strip_prefix("data:") else {
        return Ok(None);
    };
    let payload = data.trim();
    if payload.is_empty() {
        return Ok(None);
    }
    if payload == "[DONE]" {
        return Ok(Some(true));
    }

    let value: Value = serde_json::from_str(payload)
        .map_err(|e| AppError::Gateway(format!("Invalid OpenAI SSE JSON chunk: {e}")))?;

    if let Some(err_msg) = value
        .pointer("/error/message")
        .and_then(Value::as_str)
        .or_else(|| value.get("error").and_then(Value::as_str))
    {
        return Err(AppError::Gateway(format!("Gateway stream error: {err_msg}")));
    }

    if let Some(usage_obj) = value.get("usage").and_then(Value::as_object) {
        if let Some(p) = usage_obj.get("prompt_tokens").and_then(Value::as_u64) {
            reported_usage.prompt_tokens = Some(p as u32);
        }
        if let Some(c) = usage_obj.get("completion_tokens").and_then(Value::as_u64) {
            reported_usage.completion_tokens = Some(c as u32);
        }
        if let Some(t) = usage_obj.get("total_tokens").and_then(Value::as_u64) {
            reported_usage.total_tokens = Some(t as u32);
        }
    }

    if let Some(delta) = value.pointer("/choices/0/delta") {
        if let Some(reasoning_piece) = delta
            .get("reasoning_content")
            .and_then(Value::as_str)
            .or_else(|| delta.get("reasoning").and_then(Value::as_str))
        {
            let parsed = parser.push_reasoning(reasoning_piece);
            emit_parsed_chunk(
                parsed,
                content_buf,
                reasoning_buf,
                reasoning_timer,
                prepared,
                sink,
            );
        }
        if let Some(content_piece) = delta.get("content").and_then(Value::as_str) {
            let parsed = parser.push_content(content_piece);
            emit_parsed_chunk(
                parsed,
                content_buf,
                reasoning_buf,
                reasoning_timer,
                prepared,
                sink,
            );
        }
        if let Some(tc_arr) = delta.get("tool_calls").and_then(Value::as_array) {
            for item in tc_arr {
                let idx = item.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let entry = tool_calls_map.entry(idx).or_default();
                if let Some(id) = item.get("id").and_then(Value::as_str) {
                    if !id.is_empty() {
                        entry.id = id.to_string();
                    }
                }
                if let Some(func) = item.get("function") {
                    if let Some(name) = func.get("name").and_then(Value::as_str) {
                        entry.name.push_str(name);
                    }
                    if let Some(args) = func.get("arguments").and_then(Value::as_str) {
                        entry.arguments.push_str(args);
                    }
                }
            }
        }
    }

    Ok(Some(false))
}

#[allow(clippy::too_many_arguments)]
fn process_claude_sse_line(
    line: &str,
    parser: &mut ThinkStreamParser,
    content_buf: &mut String,
    reasoning_buf: &mut String,
    tool_calls_map: &mut BTreeMap<usize, ToolCallRequest>,
    reported_usage: &mut GatewayReportedUsage,
    reasoning_timer: &mut ReasoningTimer,
    prepared: &PreparedRun,
    sink: &dyn EventSink,
) -> AppResult<Option<bool>> {
    if line.is_empty() || line.starts_with(':') || line.starts_with("event:") {
        return Ok(None);
    }
    let Some(data) = line.strip_prefix("data:") else {
        return Ok(None);
    };
    let payload = data.trim();
    if payload.is_empty() {
        return Ok(None);
    }

    let value: Value = serde_json::from_str(payload)
        .map_err(|e| AppError::Gateway(format!("Invalid Claude SSE JSON chunk: {e}")))?;

    let event_type = value.get("type").and_then(Value::as_str).unwrap_or("");
    match event_type {
        "message_start" => {
            if let Some(input_tokens) = value
                .pointer("/message/usage/input_tokens")
                .and_then(Value::as_u64)
            {
                reported_usage.prompt_tokens = Some(input_tokens as u32);
            }
            if let Some(output_tokens) = value
                .pointer("/message/usage/output_tokens")
                .and_then(Value::as_u64)
            {
                reported_usage.completion_tokens = Some(output_tokens as u32);
            }
        }
        "content_block_start" => {
            if let Some(block) = value.get("content_block") {
                if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                    let idx = value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let id = block
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let name = block
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let initial_args = match block.get("input") {
                        Some(Value::Object(map)) if !map.is_empty() => {
                            serde_json::to_string(map).unwrap_or_default()
                        }
                        _ => String::new(),
                    };
                    tool_calls_map.insert(
                        idx,
                        ToolCallRequest {
                            id,
                            name,
                            arguments: initial_args,
                        },
                    );
                }
            }
        }
        "content_block_delta" => {
            if let Some(delta) = value.get("delta") {
                let delta_type = delta.get("type").and_then(Value::as_str).unwrap_or("");
                match delta_type {
                    "thinking_delta" => {
                        if let Some(thinking) = delta.get("thinking").and_then(Value::as_str) {
                            let parsed = parser.push_reasoning(thinking);
                            emit_parsed_chunk(
                                parsed,
                                content_buf,
                                reasoning_buf,
                                reasoning_timer,
                                prepared,
                                sink,
                            );
                        }
                    }
                    "text_delta" => {
                        if let Some(text) = delta.get("text").and_then(Value::as_str) {
                            let parsed = parser.push_content(text);
                            emit_parsed_chunk(
                                parsed,
                                content_buf,
                                reasoning_buf,
                                reasoning_timer,
                                prepared,
                                sink,
                            );
                        }
                    }
                    "input_json_delta" => {
                        if let Some(partial) = delta.get("partial_json").and_then(Value::as_str) {
                            let idx =
                                value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                            let entry = tool_calls_map.entry(idx).or_default();
                            entry.arguments.push_str(partial);
                        }
                    }
                    _ => {}
                }
            }
        }
        "message_delta" => {
            if let Some(input_tokens) = value
                .pointer("/usage/input_tokens")
                .and_then(Value::as_u64)
            {
                reported_usage.prompt_tokens = Some(input_tokens as u32);
            }
            if let Some(output_tokens) = value
                .pointer("/usage/output_tokens")
                .and_then(Value::as_u64)
            {
                reported_usage.completion_tokens = Some(output_tokens as u32);
            }
        }
        "message_stop" => return Ok(Some(true)),
        "error" => {
            let msg = value
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("Unknown Claude SSE error");
            return Err(AppError::Gateway(format!("Claude stream error: {msg}")));
        }
        _ => {}
    }

    Ok(Some(false))
}

fn emit_parsed_chunk(
    parsed: ParsedChunk,
    content_buf: &mut String,
    reasoning_buf: &mut String,
    reasoning_timer: &mut ReasoningTimer,
    prepared: &PreparedRun,
    sink: &dyn EventSink,
) {
    if !parsed.reasoning.is_empty() {
        reasoning_timer.on_reasoning_delta();
        reasoning_buf.push_str(&parsed.reasoning);
        sink.emit(HarnessEvent::Reasoning(HarnessDeltaPayload {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            delta: parsed.reasoning,
        }));
    }
    if !parsed.content.is_empty() {
        reasoning_timer.on_content_or_tool_after_reasoning();
        content_buf.push_str(&parsed.content);
        sink.emit(HarnessEvent::Delta(HarnessDeltaPayload {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            delta: parsed.content,
        }));
    }
}

fn emit_phase(
    sink: &dyn EventSink,
    prepared: &PreparedRun,
    phase: HarnessPhase,
    detail: Option<String>,
) {
    sink.emit(HarnessEvent::Phase(HarnessPhasePayload {
        run_id: prepared.run_id.clone(),
        conversation_id: prepared.conversation_id.clone(),
        message_id: prepared.assistant_message_id.clone(),
        phase,
        detail,
    }));
}

fn emit_error(
    sink: &dyn EventSink,
    prepared: &PreparedRun,
    message: &str,
    retry_attempt: Option<u32>,
    terminal: bool,
) {
    sink.emit(HarnessEvent::Error(HarnessErrorPayload {
        run_id: prepared.run_id.clone(),
        conversation_id: prepared.conversation_id.clone(),
        message_id: prepared.assistant_message_id.clone(),
        message: message.to_string(),
        retry_attempt,
        terminal,
    }));
}

fn combine_turn_text(acc: &str, extra: &str) -> String {
    if acc.is_empty() {
        extra.to_string()
    } else if extra.is_empty() {
        acc.to_string()
    } else {
        format!("{acc}{extra}")
    }
}

fn slice_history_before_assistant(
    active_path: &[MessageNode],
    assistant_message_id: &str,
) -> Vec<MessageNode> {
    if let Some(pos) = active_path
        .iter()
        .position(|node| node.id == assistant_message_id)
    {
        active_path[..pos].to_vec()
    } else {
        active_path.to_vec()
    }
}

fn compute_token_usage(
    fallback_prompt_tokens: u32,
    content: &str,
    reasoning: &str,
    reported: GatewayReportedUsage,
    model_spec: Option<&ModelSpec>,
) -> TokenUsage {
    let prompt_tokens = reported
        .prompt_tokens
        .filter(|&v| v > 0)
        .unwrap_or(fallback_prompt_tokens);
    let completion_tokens = reported
        .completion_tokens
        .filter(|&v| v > 0)
        .unwrap_or_else(|| estimate_tokens(content).saturating_add(estimate_tokens(reasoning)));
    let total_tokens = reported
        .total_tokens
        .filter(|&v| v > 0)
        .unwrap_or_else(|| prompt_tokens.saturating_add(completion_tokens));

    let (input_price, output_price, multiplier) = match model_spec {
        Some(spec) => (
            spec.input_price_per_1k,
            spec.output_price_per_1k,
            spec.billing_multiplier,
        ),
        None => (FALLBACK_INPUT_PRICE_PER_1K, FALLBACK_OUTPUT_PRICE_PER_1K, 1.0),
    };

    let raw_cost = ((f64::from(prompt_tokens) / 1000.0) * input_price
        + (f64::from(completion_tokens) / 1000.0) * output_price)
        * multiplier;
    let cost_usd = if raw_cost.is_finite() && raw_cost > 0.0 {
        (raw_cost * 1_000_000.0).round() / 1_000_000.0
    } else {
        0.0
    };

    TokenUsage {
        prompt_tokens,
        completion_tokens,
        total_tokens,
        cost_usd,
    }
}

fn is_claude_provider(model_spec: Option<&ModelSpec>, model_id: &str) -> bool {
    if let Some(spec) = model_spec {
        spec.provider.eq_ignore_ascii_case("claude")
            || spec.provider.eq_ignore_ascii_case("anthropic")
    } else {
        model_id.to_lowercase().starts_with("claude")
    }
}

/// Routes to native Anthropic `/v1/messages` (`x-api-key`) only when `gateway_base_url`
/// explicitly targets Anthropic (`anthropic`) or ends with `/messages`. OpenAI-compatible
/// aggregation gateways (e.g., `ai.noexp.net/v1`, One-API, OpenRouter) route all models
/// through `/v1/chat/completions` (`Authorization: Bearer`).
fn should_use_native_claude_api(
    gateway_base_url: &str,
    model_spec: Option<&ModelSpec>,
    model_id: &str,
) -> bool {
    let base = gateway_base_url
        .trim()
        .trim_end_matches('/')
        .to_ascii_lowercase();
    if base.ends_with("/messages") {
        return true;
    }
    if base.contains("anthropic") {
        return is_claude_provider(model_spec, model_id);
    }
    false
}

fn is_stream_options_rejection(err: &AppError) -> bool {
    let msg = err.to_string().to_ascii_lowercase();
    msg.contains("http 400")
        && (msg.contains("stream_options")
            || msg.contains("include_usage")
            || msg.contains("unknown field")
            || msg.contains("extra_forbidden")
            || msg.contains("unrecognized"))
}

fn resolve_openai_chat_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/chat/completions")
    } else {
        format!("{base}/v1/chat/completions")
    }
}

fn resolve_claude_messages_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/messages") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/messages")
    } else {
        format!("{base}/v1/messages")
    }
}

fn resolve_models_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/models") {
        base.to_string()
    } else if let Some(prefix) = base.strip_suffix("/chat/completions") {
        format!("{prefix}/models")
    } else if let Some(prefix) = base.strip_suffix("/messages") {
        format!("{prefix}/models")
    } else if base.ends_with("/v1") {
        format!("{base}/models")
    } else {
        format!("{base}/v1/models")
    }
}

/// Discovers live models from an OpenAI-compatible gateway (`GET {base}/v1/models`),
/// merging curated metadata from `default_models()` and synthesizing clean `ModelSpec`
/// entries for dynamic models (e.g. `gpt-6-luna`, `gpt-6.1-terra`, `gpt-4o`).
pub async fn sync_gateway_models(
    client: &reqwest::Client,
    config: &GlobalConfig,
) -> AppResult<Vec<ModelSpec>> {
    if config.gateway_base_url.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "gatewayBaseUrl cannot be empty".to_string(),
        ));
    }
    if config.api_key.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "apiKey must be configured before syncing gateway models".to_string(),
        ));
    }

    let url = resolve_models_url(&config.gateway_base_url);
    let response = client
        .get(&url)
        .timeout(Duration::from_secs(15))
        .bearer_auth(config.api_key.trim())
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| AppError::Gateway(format!("Failed to query gateway models at {url}: {e}")))?;

    let status = response.status();
    if !status.is_success() {
        let code = status.as_u16();
        let body = response.text().await.unwrap_or_default();
        let detail = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| {
                v.pointer("/error/message")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            })
            .unwrap_or_else(|| body.trim().chars().take(200).collect());
        return Err(AppError::Gateway(if detail.is_empty() {
            format!("Gateway /v1/models returned HTTP {code}")
        } else {
            format!("Gateway /v1/models returned HTTP {code}: {detail}")
        }));
    }

    let payload: Value = response
        .json()
        .await
        .map_err(|e| AppError::Gateway(format!("Invalid JSON from gateway /v1/models: {e}")))?;

    let raw_items = payload
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| payload.get("models").and_then(Value::as_array))
        .ok_or_else(|| {
            AppError::Gateway("Gateway /v1/models response missing 'data' array".to_string())
        })?;

    let mut seen: Vec<String> = Vec::new();
    let mut specs: Vec<ModelSpec> = Vec::new();
    for item in raw_items {
        let Some(raw_id) = item
            .get("id")
            .and_then(Value::as_str)
            .or_else(|| item.as_str())
        else {
            continue;
        };
        let id = raw_id.trim();
        if id.is_empty() || seen.iter().any(|s| s == id) {
            continue;
        }
        seen.push(id.to_string());

        let display_name = item
            .get("display_name")
            .and_then(Value::as_str)
            .or_else(|| item.get("displayName").and_then(Value::as_str))
            .or_else(|| item.get("name").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let owned_by = item
            .get("owned_by")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let explicit_ctx = item
            .get("context_window")
            .or_else(|| item.get("context_length"))
            .or_else(|| item.get("max_model_len"))
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .filter(|&v| v > 0);

        let mut spec = find_model(id)
            .unwrap_or_else(|| synthesize_model_spec(id, display_name, owned_by, explicit_ctx));
        if let Some(name) = display_name {
            spec.name = name.to_string();
        }
        if let Some(ctx) = explicit_ctx {
            spec.context_window = ctx;
        }
        specs.push(spec);
    }

    if specs.is_empty() {
        return Err(AppError::Gateway(
            "Gateway /v1/models returned an empty model list".to_string(),
        ));
    }

    Ok(specs)
}

fn synthesize_model_spec(
    id: &str,
    display_name: Option<&str>,
    owned_by: Option<&str>,
    explicit_ctx: Option<u32>,
) -> ModelSpec {
    let lower = id.to_ascii_lowercase();
    let owned = owned_by.unwrap_or("").to_ascii_lowercase();
    let provider = if lower.contains("claude") || owned.contains("anthropic") {
        "claude".to_string()
    } else if lower.contains("gemini") || owned.contains("google") {
        "google".to_string()
    } else if lower.contains("deepseek") || owned.contains("deepseek") {
        "deepseek".to_string()
    } else if !owned.is_empty() && owned != "system" && owned != "organization-owner" {
        owned
    } else {
        "openai".to_string()
    };

    let mut tags: Vec<String> = Vec::new();
    if lower.contains("r1")
        || lower.starts_with("o1")
        || lower.starts_with("o3")
        || lower.starts_with("o4")
        || lower.contains("think")
        || lower.contains("reason")
        || lower.contains("astra")
        || lower.contains("sol")
        || lower.contains("claude")
        || lower.contains("gemini-2.5")
    {
        tags.push("Reasoning".to_string());
    }
    if lower.contains("gpt-4o")
        || lower.contains("gpt-4.1")
        || lower.contains("gpt-5")
        || lower.contains("gpt-6")
        || lower.contains("claude")
        || lower.contains("gemini")
        || lower.contains("vision")
    {
        tags.push("Vision".to_string());
    }
    if lower.contains("gpt") || lower.contains("claude") || lower.contains("gemini") {
        tags.push("Tools".to_string());
    }
    if lower.contains("mini")
        || lower.contains("nano")
        || lower.contains("luna")
        || lower.contains("flash")
        || lower.contains("haiku")
    {
        tags.push("Fast".to_string());
    }
    if lower.contains("coder") || lower.contains("code") || lower.contains("terra") {
        tags.push("Code".to_string());
    }
    if tags.is_empty() {
        tags.push("Gateway".to_string());
    }

    let context_window = explicit_ctx.unwrap_or_else(|| {
        if lower.contains("gemini-2.5") || lower.contains("gpt-4.1") {
            1_000_000
        } else if lower.contains("claude") || lower.contains("gpt-6") || lower.starts_with("o3") {
            200_000
        } else {
            128_000
        }
    });

    let (input_price_per_1k, output_price_per_1k, billing_multiplier) = match lower.as_str() {
        "gpt-6-luna" => (0.00006, 0.0003, 0.2),
        "gpt-6.1-terra" => (0.0006, 0.003, 0.5),
        "gpt-6-sol" | "gpt-6.1-sol" | "gpt-6.2-sol" => (0.0012, 0.006, 1.0),
        "gpt-6.2-astra" => (0.0048, 0.024, 2.5),
        s if s.contains("mini") || s.contains("flash") || s.contains("haiku") => {
            (0.00015, 0.0006, 0.3)
        }
        _ => (FALLBACK_INPUT_PRICE_PER_1K, FALLBACK_OUTPUT_PRICE_PER_1K, 1.0),
    };

    ModelSpec {
        id: id.to_string(),
        name: display_name.unwrap_or(id).to_string(),
        provider,
        tags,
        billing_multiplier,
        context_window,
        input_price_per_1k,
        output_price_per_1k,
    }
}

fn derive_conversation_title(content: &str) -> Option<String> {
    let first_line = content.lines().next().unwrap_or("").trim();
    if first_line.is_empty() {
        return None;
    }
    let truncated: String = first_line.chars().take(48).collect();
    if first_line.chars().count() > 48 {
        Some(format!("{}...", truncated.trim_end()))
    } else {
        Some(truncated)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;
    use crate::models::{Attachment, RiskCategory};
    use crate::ssh::SshRawOutput;

    fn setup_runner_with_gateway(
        gateway_url: String,
        max_retries: u32,
        balance_usd: f64,
    ) -> (Arc<SqliteStore>, Arc<TreeEngine>, HarnessRunner) {
        let store = Arc::new(SqliteStore::open_in_memory().expect("in-memory sqlite"));
        let config = GlobalConfig {
            gateway_base_url: gateway_url,
            api_key: "sk-test-gateway-key".to_string(),
            global_user_rules: "Be concise and cite facts.".to_string(),
            balance_usd,
            default_model: "gpt-4.1".to_string(),
            max_self_heal_retries: max_retries,
        };
        store.save_config(&config).expect("save config");
        let tree = Arc::new(TreeEngine::new((*store).clone()));
        let runner = HarnessRunner::new(Arc::clone(&store), Arc::clone(&tree));
        (store, tree, runner)
    }

    async fn read_http_request(socket: &mut tokio::net::TcpStream) -> String {
        let mut buf = vec![0_u8; 65_536];
        let mut total = 0;
        loop {
            let n = socket.read(&mut buf[total..]).await.expect("read req");
            if n == 0 {
                break;
            }
            total += n;
            let text = String::from_utf8_lossy(&buf[..total]);
            if let Some(header_end) = text.find("\r\n\r\n") {
                let headers = &text[..header_end];
                let content_len = headers
                    .lines()
                    .find_map(|l| {
                        let lower = l.to_ascii_lowercase();
                        lower
                            .strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if total >= header_end + 4 + content_len {
                    break;
                }
            }
            if total == buf.len() {
                break;
            }
        }
        String::from_utf8_lossy(&buf[..total]).to_string()
    }

    #[test]
    fn think_stream_parser_handles_arbitrary_chunk_splits_and_utf8() {
        let mut parser = ThinkStreamParser::new();
        let chunks = [
            "Intro ",
            "<t",
            "hi",
            "nk>深度思",
            "考 step 1",
            "</th",
            "in",
            "k>Final ",
            "<div>HTML</div>",
            " answer!",
        ];

        let mut reasoning = String::new();
        let mut content = String::new();
        for c in chunks {
            let parsed = parser.push_content(c);
            reasoning.push_str(&parsed.reasoning);
            content.push_str(&parsed.content);
        }
        let tail = parser.finish();
        reasoning.push_str(&tail.reasoning);
        content.push_str(&tail.content);

        assert_eq!(reasoning, "深度思考 step 1");
        assert_eq!(content, "Intro Final <div>HTML</div> answer!");
    }

    #[test]
    fn loop_guard_breaks_on_max_steps_and_duplicate_signatures() {
        let mut guard_steps = LoopGuard::new(3, 5);
        assert!(guard_steps.record_step("ssh_exec", r#"{"command":"uptime"}"#).is_ok());
        assert!(guard_steps.record_step("ssh_exec", r#"{"command":"df -h"}"#).is_ok());
        assert!(guard_steps.record_step("ssh_exec", r#"{"command":"free -m"}"#).is_ok());
        let err = guard_steps
            .record_step("ssh_exec", r#"{"command":"ps aux"}"#)
            .expect_err("step 4 should break loop");
        assert!(matches!(err, AppError::LoopBroken(_)));

        // Duplicate detection canonicalizes JSON key order
        let mut guard_dup = LoopGuard::new(8, 2);
        assert!(guard_dup
            .record_step("ssh_exec", r#"{"profile_id":"p1","command":"uptime"}"#)
            .is_ok());
        assert!(guard_dup
            .record_step("ssh_exec", r#"{"command":"uptime","profile_id":"p1"}"#)
            .is_ok());
        let dup_err = guard_dup
            .record_step("ssh_exec", r#"{"profile_id": "p1", "command": "uptime"}"#)
            .expect_err("3rd identical call should trip circuit breaker");
        assert!(matches!(dup_err, AppError::LoopBroken(_)));
    }

    #[test]
    fn spawn_outside_tokio_runtime_returns_internal_error_without_panicking() {
        let (store, tree, runner) =
            setup_runner_with_gateway("https://api.openai.com/v1".to_string(), 1, 10.0);
        let conv = store
            .create_conversation(Some("Sync Guard".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv");
        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});

        let send_err = runner
            .spawn_send_message(
                SendMessageRequest {
                    conversation_id: conv.id.clone(),
                    parent_id: None,
                    content: "Hello outside runtime".to_string(),
                    model: Some("gpt-4.1".to_string()),
                    preset_id: None,
                    attachments: vec![],
                    enable_thinking: false,
                    enable_browser: false,
                },
                Arc::clone(&sink),
            )
            .expect_err("must return typed error outside Tokio runtime");
        assert!(matches!(send_err, AppError::Internal(_)));

        // Confirm no orphan message nodes were persisted when runtime guard fails.
        let view = tree.get_tree_view(&conv.id).expect("tree view");
        assert!(view.nodes.is_empty());

        let retry_err = runner
            .spawn_retry_message(
                RetryMessageRequest {
                    conversation_id: conv.id,
                    target_assistant_id: "non-existent".to_string(),
                    model: "gpt-4.1".to_string(),
                    enable_thinking: false,
                    enable_browser: false,
                },
                sink,
            )
            .expect_err("retry must return typed error outside Tokio runtime");
        assert!(matches!(retry_err, AppError::Internal(_)));
    }

    #[test]
    fn multimodal_payloads_serialize_images_for_openai_and_claude() {
        let msg = CompiledMessage {
            role: "user".to_string(),
            content: "Describe this screenshot".to_string(),
            attachments: vec![Attachment {
                id: "img-1".to_string(),
                kind: "image".to_string(),
                name: "shot.png".to_string(),
                mime_type: "image/png".to_string(),
                data_url_or_path: "data:image/png;base64,iVBORw0KGgo=".to_string(),
                size_bytes: 128,
            }],
        };

        let openai_val = build_openai_message_content(&msg);
        let openai_arr = openai_val.as_array().expect("openai array");
        assert_eq!(openai_arr.len(), 2);
        assert_eq!(openai_arr[0]["type"], "text");
        assert_eq!(openai_arr[1]["type"], "image_url");
        assert_eq!(
            openai_arr[1]["image_url"]["url"],
            "data:image/png;base64,iVBORw0KGgo="
        );

        let claude_val = build_claude_message_content(&msg);
        let claude_arr = claude_val.as_array().expect("claude array");
        assert_eq!(claude_arr.len(), 2);
        assert_eq!(claude_arr[0]["type"], "text");
        assert_eq!(claude_arr[1]["type"], "image");
        assert_eq!(claude_arr[1]["source"]["type"], "base64");
        assert_eq!(claude_arr[1]["source"]["media_type"], "image/png");
        assert_eq!(claude_arr[1]["source"]["data"], "iVBORw0KGgo=");
    }

    #[tokio::test]
    async fn openai_sse_split_think_tags_usage_auto_title_and_reasoning_duration() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let req = read_http_request(&mut socket).await;
            assert!(req.contains("POST /v1/chat/completions"));
            assert!(req
                .to_ascii_lowercase()
                .contains("authorization: bearer sk-test-gateway-key"));

            let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            socket.write_all(headers.as_bytes()).await.expect("write headers");

            let frames = [
                "data: {\"choices\":[{\"delta\":{\"content\":\"<thi\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"nk>Checking facts\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"</thi\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"nk>Hello \"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"Prism!\"}}],\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":500,\"total_tokens\":1500}}\n\n",
                "data: [DONE]\n\n",
            ];
            for frame in frames {
                let chunk = format!("{:x}\r\n{}\r\n", frame.len(), frame);
                socket.write_all(chunk.as_bytes()).await.expect("write chunk");
                socket.flush().await.expect("flush");
            }
            socket.write_all(b"0\r\n\r\n").await.expect("write end");
        });

        let (store, _tree, runner) =
            setup_runner_with_gateway(format!("http://{addr}/v1"), 2, 10.0);
        // Create conversation with UI's default "New Chat" title to verify auto-title fix.
        let conv = store
            .create_conversation(
                Some("New Chat".to_string()),
                Some("gpt-4.1".to_string()),
                Some("code-review".to_string()),
            )
            .expect("create conv");

        let events: Arc<Mutex<Vec<HarnessEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let sink_events = Arc::clone(&events);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
            sink_events.lock().expect("lock events").push(ev);
        });

        let req = SendMessageRequest {
            conversation_id: conv.id.clone(),
            parent_id: None,
            content: "Say hello to Prism workspace".to_string(),
            model: Some("gpt-4.1".to_string()),
            preset_id: None,
            attachments: vec![],
            enable_thinking: true,
            enable_browser: false,
        };
        let (started, prepared) = runner.prepare_send_message(&req).expect("prepare");
        assert!(started.user_message_id.is_some());

        let updated_conv = store.get_conversation(&conv.id).expect("updated conv");
        assert_eq!(updated_conv.title, "Say hello to Prism workspace");

        let outcome = runner.execute_run(prepared, sink).await.expect("execute");
        assert!(!outcome.cancelled);
        assert_eq!(outcome.reasoning.as_deref(), Some("Checking facts"));
        assert_eq!(outcome.content, "Hello Prism!");
        assert!(outcome.reasoning_duration_ms.is_some());

        let usage = outcome.usage.expect("usage recorded");
        assert_eq!(usage.prompt_tokens, 1000);
        assert_eq!(usage.completion_tokens, 500);
        assert_eq!(usage.total_tokens, 1500);
        assert!((usage.cost_usd - 0.006).abs() < 1e-6);
        assert!((outcome.balance_usd - 9.994).abs() < 1e-6);

        let persisted = store
            .get_message_node(&started.assistant_message_id)
            .expect("persisted node");
        assert_eq!(persisted.content, "Hello Prism!");
        assert_eq!(persisted.reasoning.as_deref(), Some("Checking facts"));
        assert!(persisted.reasoning_duration_ms.is_some());
        assert!(persisted.token_usage.is_some());

        let captured = events.lock().expect("lock").clone();
        assert!(captured.iter().any(|e| matches!(
            e,
            HarnessEvent::Done(d) if d.reasoning_duration_ms.is_some()
        )));

        server.await.expect("server join");
    }

    #[tokio::test]
    async fn claude_sse_thinking_delta_and_text_delta() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let req = read_http_request(&mut socket).await;
            assert!(req.contains("POST /v1/messages"));
            assert!(req
                .to_ascii_lowercase()
                .contains("x-api-key: sk-test-gateway-key"));
            assert!(req
                .to_ascii_lowercase()
                .contains("anthropic-version: 2023-06-01"));

            let sse = concat!(
                "event: message_start\n",
                "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":500,\"output_tokens\":0}}}\n\n",
                "event: content_block_delta\n",
                "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Analyzing borrow lifetimes...\"}}\n\n",
                "event: content_block_delta\n",
                "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Lifetimes ensure references stay valid.\"}}\n\n",
                "event: message_delta\n",
                "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":200}}\n\n",
                "event: message_stop\n",
                "data: {\"type\":\"message_stop\"}\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            socket.write_all(resp.as_bytes()).await.expect("write");
        });

        let (store, _tree, runner) =
            setup_runner_with_gateway(format!("http://{addr}/v1/messages"), 2, 15.0);
        let conv = store
            .create_conversation(
                Some("Claude Test".to_string()),
                Some("claude-sonnet-4".to_string()),
                None,
            )
            .expect("create conv");

        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});
        let req = SendMessageRequest {
            conversation_id: conv.id,
            parent_id: None,
            content: "Explain Rust lifetimes".to_string(),
            model: Some("claude-sonnet-4".to_string()),
            preset_id: None,
            attachments: vec![],
            enable_thinking: true,
            enable_browser: false,
        };
        let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
        let outcome = runner.execute_run(prepared, sink).await.expect("execute");

        assert_eq!(
            outcome.reasoning.as_deref(),
            Some("Analyzing borrow lifetimes...")
        );
        assert!(outcome.reasoning_duration_ms.is_some());
        assert_eq!(outcome.content, "Lifetimes ensure references stay valid.");
        let usage = outcome.usage.expect("usage");
        assert_eq!(usage.prompt_tokens, 500);
        assert_eq!(usage.completion_tokens, 200);
        assert!((usage.cost_usd - 0.0045).abs() < 1e-6);
        assert!((outcome.balance_usd - 14.9955).abs() < 1e-6);

        server.await.expect("server join");
    }

    #[tokio::test]
    async fn cancellation_mid_stream_persists_partial_content_and_emits_cancelled() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let _ = read_http_request(&mut socket).await;
            let headers = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
            socket.write_all(headers.as_bytes()).await.expect("headers");

            let frame1 = "data: {\"choices\":[{\"delta\":{\"content\":\"Partial answer \"}}]}\n\n";
            let chunk1 = format!("{:x}\r\n{}\r\n", frame1.len(), frame1);
            socket.write_all(chunk1.as_bytes()).await.expect("chunk1");
            socket.flush().await.expect("flush");

            tokio::time::sleep(Duration::from_secs(5)).await;
        });

        let (store, _tree, runner) =
            setup_runner_with_gateway(format!("http://{addr}/v1"), 2, 10.0);
        let conv = store
            .create_conversation(
                Some("Cancel Test".to_string()),
                Some("gpt-4.1".to_string()),
                None,
            )
            .expect("conv");

        let events: Arc<Mutex<Vec<HarnessEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let runner_for_cancel = runner.clone();
        let events_for_sink = Arc::clone(&events);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
            if let HarnessEvent::Delta(ref d) = ev {
                let _ = runner_for_cancel.cancel_run(&d.run_id);
            }
            events_for_sink.lock().expect("lock").push(ev);
        });

        let req = SendMessageRequest {
            conversation_id: conv.id,
            parent_id: None,
            content: "Stream slowly".to_string(),
            model: Some("gpt-4.1".to_string()),
            preset_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
        };
        let (started, prepared) = runner.prepare_send_message(&req).expect("prepare");
        let outcome = runner.execute_run(prepared, sink).await.expect("cancelled ok");

        assert!(outcome.cancelled);
        assert_eq!(outcome.content, "Partial answer ");
        let persisted = store
            .get_message_node(&started.assistant_message_id)
            .expect("persisted partial");
        assert_eq!(persisted.content, "Partial answer ");

        let captured = events.lock().expect("lock").clone();
        assert!(captured.iter().any(|e| matches!(
            e,
            HarnessEvent::Phase(p) if p.phase == HarnessPhase::Cancelled
        )));

        server.abort();
    }

    #[tokio::test]
    async fn bounded_self_healing_retries_transient_500_with_non_terminal_flag_and_terminal_on_exhaustion()
    {
        // Case 1: transient 503 succeeds on retry 1 (`terminal: false`)
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let attempts = Arc::new(AtomicUsize::new(0));
        let server_attempts = Arc::clone(&attempts);

        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().await.expect("accept");
                let _ = read_http_request(&mut socket).await;
                let n = server_attempts.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    let body = "upstream overloaded";
                    let resp = format!(
                        "HTTP/1.1 503 Service Unavailable\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    socket.write_all(resp.as_bytes()).await.expect("write 503");
                } else {
                    let sse = concat!(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"Recovered response\"}}]}\n\n",
                        "data: [DONE]\n\n"
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        sse.len(),
                        sse
                    );
                    socket.write_all(resp.as_bytes()).await.expect("write 200");
                }
            }
        });

        let (store, _tree, runner) =
            setup_runner_with_gateway(format!("http://{addr}/v1"), 2, 10.0);
        let conv = store
            .create_conversation(
                Some("Retry Test".to_string()),
                Some("gpt-4.1".to_string()),
                None,
            )
            .expect("conv");

        let events: Arc<Mutex<Vec<HarnessEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events_sink = Arc::clone(&events);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
            events_sink.lock().expect("lock").push(ev);
        });

        let req = SendMessageRequest {
            conversation_id: conv.id,
            parent_id: None,
            content: "Test transient retry".to_string(),
            model: Some("gpt-4.1".to_string()),
            preset_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
        };
        let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
        let outcome = runner.execute_run(prepared, sink).await.expect("recovered");

        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        assert_eq!(outcome.content, "Recovered response");

        let captured = events.lock().expect("lock").clone();
        assert!(captured.iter().any(|e| matches!(
            e,
            HarnessEvent::Error(err) if err.retry_attempt == Some(1) && !err.terminal
        )));
        server.await.expect("server join");

        // Case 2: exhausted retries emit `terminal: true`
        let listener2 = TcpListener::bind("127.0.0.1:0").await.expect("bind2");
        let addr2 = listener2.local_addr().expect("addr2");
        let server2 = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut socket, _) = listener2.accept().await.expect("accept2");
                let _ = read_http_request(&mut socket).await;
                let body = "still failing";
                let resp = format!(
                    "HTTP/1.1 502 Bad Gateway\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                socket.write_all(resp.as_bytes()).await.expect("write 502");
            }
        });

        let (store2, _tree2, runner2) =
            setup_runner_with_gateway(format!("http://{addr2}/v1"), 1, 10.0);
        let conv2 = store2
            .create_conversation(
                Some("Exhausted Retry".to_string()),
                Some("gpt-4.1".to_string()),
                None,
            )
            .expect("conv2");

        let events2: Arc<Mutex<Vec<HarnessEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events2_sink = Arc::clone(&events2);
        let sink2: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
            events2_sink.lock().expect("lock").push(ev);
        });

        let req2 = SendMessageRequest {
            conversation_id: conv2.id,
            parent_id: None,
            content: "Fail permanently".to_string(),
            model: Some("gpt-4.1".to_string()),
            preset_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
        };
        let (_started2, prepared2) = runner2.prepare_send_message(&req2).expect("prepare2");
        let err = runner2
            .execute_run(prepared2, sink2)
            .await
            .expect_err("should fail after retries exhausted");
        assert!(matches!(err, AppError::Gateway(_)));

        let captured2 = events2.lock().expect("lock").clone();
        assert!(captured2.iter().any(|e| matches!(
            e,
            HarnessEvent::Error(err) if err.retry_attempt == Some(1) && !err.terminal
        )));
        assert!(captured2.iter().any(|e| matches!(
            e,
            HarnessEvent::Error(err) if err.retry_attempt == Some(1) && err.terminal
        )));
        server2.await.expect("server2 join");
    }

    #[tokio::test]
    async fn openai_agentic_ssh_tool_loop_with_hitl_approval_and_offloading() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            // Turn 1: model calls high-risk SSH command on prod-app-01
            let (mut s1, _) = listener.accept().await.expect("accept 1");
            let req1 = read_http_request(&mut s1).await;
            assert!(req1.contains("\"tools\""));
            assert!(req1.contains("\"ssh_exec\""));
            let sse1 = concat!(
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_ssh_1\",\"type\":\"function\",\"function\":{\"name\":\"ssh_exec\",\"arguments\":\"{\\\"profile_id\\\":\\\"prod-app-01\\\",\\\"command\\\":\\\"systemctl restart nginx\\\"}\"}}]}}]}\n\n",
                "data: [DONE]\n\n"
            );
            let resp1 = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse1.len(),
                sse1
            );
            s1.write_all(resp1.as_bytes()).await.expect("write 1");

            // Turn 2: model receives tool result (including offloaded ref) and outputs final answer
            let (mut s2, _) = listener.accept().await.expect("accept 2");
            let req2 = read_http_request(&mut s2).await;
            assert!(req2.contains("\"role\":\"tool\""));
            assert!(req2.contains("call_ssh_1"));
            assert!(req2.contains("fetch_ref("));
            let sse2 = concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"Nginx restarted cleanly and verbose logs were offloaded.\"}}]}\n\n",
                "data: [DONE]\n\n"
            );
            let resp2 = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse2.len(),
                sse2
            );
            s2.write_all(resp2.as_bytes()).await.expect("write 2");
        });

        let store = Arc::new(SqliteStore::open_in_memory().expect("sqlite"));
        let config = GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-tool-test".to_string(),
            balance_usd: 10.0,
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        };
        store.save_config(&config).expect("save config");
        let tree = Arc::new(TreeEngine::new((*store).clone()));
        let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
        let approvals = Arc::new(ApprovalGate::new());
        let mock_ssh = Arc::new(MockSshExecutor::new());
        // Produce oversized stdout (> 2400 chars) to exercise automatic offload store persistence.
        mock_ssh.set_next_output(SshRawOutput {
            exit_code: 0,
            stdout: "nginx-reload-log-line\n".repeat(200),
            stderr: String::new(),
            duration_ms: 42,
        });
        let ssh = Arc::new(SshManager::new(
            Arc::clone(&store),
            mock_ssh.clone() as Arc<dyn crate::ssh::SshExecutor>,
        ));
        // Explicitly seed test fixture profile (fresh DB no longer seeds example SSH hosts [T-02]).
        store
            .save_ssh_profile(&crate::models::SshProfile {
                id: "prod-app-01".to_string(),
                label: "prod-app-01".to_string(),
                host: "10.0.1.10".to_string(),
                port: 22,
                username: "ops".to_string(),
                identity_file: None,
                read_only_mode: true,
                status: SshStatus::Disconnected,
                last_error: None,
                updated_at: String::new(),
            })
            .expect("save test ssh fixture");
        // Connect prod-app-01 so ssh_tool_enabled activates for connected/readonly profiles.
        ssh.connect_profile("prod-app-01", true)
            .await
            .expect("connect mock ssh");
        let runner = HarnessRunner::with_tools(
            Arc::clone(&store),
            Arc::clone(&tree),
            browser,
            Arc::clone(&approvals),
            ssh,
        );

        let conv = store
            .create_conversation(Some("SSH Ops".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv");

        let events: Arc<Mutex<Vec<HarnessEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events_sink = Arc::clone(&events);
        let approvals_sink = Arc::clone(&approvals);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
            if let HarnessEvent::ApprovalRequired(ref req) = ev {
                assert_eq!(req.category, RiskCategory::HighRiskSsh);
                let _ = approvals_sink.resolve_approval(
                    &req.request_id,
                    true,
                    Some("Approved in ops test".to_string()),
                );
            }
            events_sink.lock().expect("lock").push(ev);
        });

        let req = SendMessageRequest {
            conversation_id: conv.id,
            parent_id: None,
            content: "Restart nginx on prod-app-01".to_string(),
            model: Some("gpt-4.1".to_string()),
            preset_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
        };
        let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
        let outcome = runner.execute_run(prepared, sink).await.expect("tool loop ok");

        assert!(outcome.content.contains("Nginx restarted cleanly"));
        assert!(store.count_offloaded_refs().expect("count refs") >= 1);
        assert_eq!(mock_ssh.recorded_commands().len(), 1);

        let captured = events.lock().expect("lock").clone();
        assert!(captured.iter().any(|e| matches!(
            e,
            HarnessEvent::Phase(p) if p.phase == HarnessPhase::AwaitingApproval
        )));
        assert!(captured.iter().any(|e| matches!(
            e,
            HarnessEvent::ApprovalResolved(r) if r.approved
        )));

        server.await.expect("server join");
    }

    #[tokio::test]
    async fn claude_agentic_browser_tool_hitl_rejection_halts_before_execution() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let req = read_http_request(&mut socket).await;
            assert!(req.contains("\"ego_browser_run\""));
            let sse = concat!(
                "event: message_start\n",
                "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":300,\"output_tokens\":0}}}\n\n",
                "event: content_block_start\n",
                "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_pay_1\",\"name\":\"ego_browser_run\",\"input\":{}}}\n\n",
                "event: content_block_delta\n",
                "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"actions\\\":[{\\\"type\\\":\\\"click\\\",\\\"selector\\\":\\\"#pay-now-checkout\\\"}]}\"}}\n\n",
                "event: message_stop\n",
                "data: {\"type\":\"message_stop\"}\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            socket.write_all(resp.as_bytes()).await.expect("write");
        });

        let store = Arc::new(SqliteStore::open_in_memory().expect("sqlite"));
        let config = GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1/messages"),
            api_key: "sk-claude-tool".to_string(),
            default_model: "claude-sonnet-4".to_string(),
            ..Default::default()
        };
        store.save_config(&config).expect("save");
        let tree = Arc::new(TreeEngine::new((*store).clone()));
        let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
        let approvals = Arc::new(ApprovalGate::new());
        let ssh = Arc::new(SshManager::new(
            Arc::clone(&store),
            Arc::new(MockSshExecutor::new()),
        ));
        let runner = HarnessRunner::with_tools(
            Arc::clone(&store),
            Arc::clone(&tree),
            browser,
            Arc::clone(&approvals),
            ssh,
        );

        let conv = store
            .create_conversation(
                Some("Checkout Guard".to_string()),
                Some("claude-sonnet-4".to_string()),
                None,
            )
            .expect("conv");

        let approvals_sink = Arc::clone(&approvals);
        let events: Arc<Mutex<Vec<HarnessEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let events_sink = Arc::clone(&events);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
            if let HarnessEvent::ApprovalRequired(ref req) = ev {
                assert_eq!(req.category, RiskCategory::Payment);
                let _ = approvals_sink.resolve_approval(
                    &req.request_id,
                    false,
                    Some("User blocked checkout".to_string()),
                );
            }
            events_sink.lock().expect("lock").push(ev);
        });

        let req = SendMessageRequest {
            conversation_id: conv.id,
            parent_id: None,
            content: "Click checkout button".to_string(),
            model: Some("claude-sonnet-4".to_string()),
            preset_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: true,
        };
        let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
        let err = runner
            .execute_run(prepared, sink)
            .await
            .expect_err("payment rejection should halt run");
        assert!(matches!(err, AppError::ApprovalRejected(_)));

        let captured = events.lock().expect("lock").clone();
        assert!(captured.iter().any(|e| matches!(
            e,
            HarnessEvent::ApprovalResolved(r) if !r.approved
        )));
        assert!(captured.iter().any(|e| matches!(
            e,
            HarnessEvent::Error(e) if e.terminal
        )));

        server.await.expect("server join");
    }

    #[tokio::test]
    async fn retry_message_with_model_creates_sibling_branch_and_streams() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let _ = read_http_request(&mut socket).await;
            let sse = concat!(
                "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"DeepSeek reasoning\"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"DeepSeek sibling answer\"}}]}\n\n",
                "data: [DONE]\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            socket.write_all(resp.as_bytes()).await.expect("write");
        });

        let (store, tree, runner) =
            setup_runner_with_gateway(format!("http://{addr}/v1"), 1, 10.0);
        let conv = store
            .create_conversation(
                Some("Sibling Test".to_string()),
                Some("gpt-4.1".to_string()),
                None,
            )
            .expect("conv");
        let u1 = tree
            .add_message_branch(
                &conv.id,
                None,
                MessageRole::User,
                None,
                "Compare models".to_string(),
                None,
                vec![],
                None,
            )
            .expect("u1");
        let a1 = tree
            .add_message_branch(
                &conv.id,
                Some(u1.id.clone()),
                MessageRole::Assistant,
                Some("gpt-4.1".to_string()),
                "GPT answer".to_string(),
                None,
                vec![],
                None,
            )
            .expect("a1");

        let retry_req = RetryMessageRequest {
            conversation_id: conv.id.clone(),
            target_assistant_id: a1.id.clone(),
            model: "deepseek-r1".to_string(),
            enable_thinking: true,
            enable_browser: false,
        };
        let (started, prepared) = runner.prepare_retry_message(&retry_req).expect("prepare retry");
        assert!(started.user_message_id.is_none());
        assert_ne!(started.assistant_message_id, a1.id);

        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});
        let outcome = runner.execute_run(prepared, sink).await.expect("execute retry");
        assert_eq!(outcome.reasoning.as_deref(), Some("DeepSeek reasoning"));
        assert_eq!(outcome.content, "DeepSeek sibling answer");

        let view = tree.get_tree_view(&conv.id).expect("tree view");
        let parent = view.nodes.get(&u1.id).expect("parent");
        assert_eq!(parent.children_ids.len(), 2);
        assert_eq!(
            parent.active_child_id.as_deref(),
            Some(started.assistant_message_id.as_str())
        );

        server.await.expect("server join");
    }

    #[tokio::test]
    async fn normal_chat_omits_tools_and_routes_claude_through_openai_aggregation_gateway() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let req = read_http_request(&mut socket).await;
            // Claude model on a generic OpenAI-compatible gateway must use /v1/chat/completions + Bearer.
            assert!(req.contains("POST /v1/chat/completions"));
            assert!(req
                .to_ascii_lowercase()
                .contains("authorization: bearer sk-test-gateway-key"));
            // Idle chat (browser off, SSH disconnected, 0 offloaded refs) must NOT send "tools".
            assert!(!req.contains("\"tools\""));

            let sse = concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"Routed via OpenAI gateway.\"}}]}\n\n",
                "data: [DONE]\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            socket.write_all(resp.as_bytes()).await.expect("write");
        });

        let (store, _tree, runner) =
            setup_runner_with_gateway(format!("http://{addr}/v1"), 1, 10.0);
        let conv = store
            .create_conversation(
                Some("Gateway Route".to_string()),
                Some("claude-sonnet-4".to_string()),
                None,
            )
            .expect("conv");

        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});
        let req = SendMessageRequest {
            conversation_id: conv.id,
            parent_id: None,
            content: "Hello aggregation gateway".to_string(),
            model: Some("claude-sonnet-4".to_string()),
            preset_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
        };
        let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
        let outcome = runner.execute_run(prepared, sink).await.expect("ok");
        assert_eq!(outcome.content, "Routed via OpenAI gateway.");

        server.await.expect("server join");
    }

    #[tokio::test]
    async fn openai_stream_options_400_falls_back_cleanly() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            // Request 1 includes stream_options -> reject with HTTP 400
            let (mut s1, _) = listener.accept().await.expect("accept 1");
            let req1 = read_http_request(&mut s1).await;
            assert!(req1.contains("\"stream_options\""));
            let err_body = r#"{"error":{"message":"Unknown field: stream_options"}}"#;
            let resp1 = format!(
                "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                err_body.len(),
                err_body
            );
            s1.write_all(resp1.as_bytes()).await.expect("write 400");

            // Request 2 omits stream_options -> succeed
            let (mut s2, _) = listener.accept().await.expect("accept 2");
            let req2 = read_http_request(&mut s2).await;
            assert!(!req2.contains("\"stream_options\""));
            let sse = concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"Fallback succeeded.\"}}]}\n\n",
                "data: [DONE]\n\n"
            );
            let resp2 = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse.len(),
                sse
            );
            s2.write_all(resp2.as_bytes()).await.expect("write 200");
        });

        let (store, _tree, runner) =
            setup_runner_with_gateway(format!("http://{addr}/v1"), 0, 10.0);
        let conv = store
            .create_conversation(Some("Stream Options".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv");

        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});
        let req = SendMessageRequest {
            conversation_id: conv.id,
            parent_id: None,
            content: "Test stream_options fallback".to_string(),
            model: Some("gpt-4.1".to_string()),
            preset_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
        };
        let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
        let outcome = runner.execute_run(prepared, sink).await.expect("fallback ok");
        assert_eq!(outcome.content, "Fallback succeeded.");

        server.await.expect("server join");
    }

    #[tokio::test]
    async fn openai_http_200_raw_json_error_returns_gateway_error() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let _ = read_http_request(&mut socket).await;
            let body = r#"{"error":{"message":"Quota exceeded for token"}}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(resp.as_bytes()).await.expect("write");
        });

        let (store, _tree, runner) =
            setup_runner_with_gateway(format!("http://{addr}/v1"), 1, 10.0);
        let conv = store
            .create_conversation(Some("Raw JSON Error".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv");

        let sink: Arc<dyn EventSink> = Arc::new(|_ev: HarnessEvent| {});
        let req = SendMessageRequest {
            conversation_id: conv.id,
            parent_id: None,
            content: "Trigger proxy 200 error".to_string(),
            model: Some("gpt-4.1".to_string()),
            preset_id: None,
            attachments: vec![],
            enable_thinking: false,
            enable_browser: false,
        };
        let (_started, prepared) = runner.prepare_send_message(&req).expect("prepare");
        let err = runner
            .execute_run(prepared, sink)
            .await
            .expect_err("raw json error must fail");
        assert!(matches!(err, AppError::Gateway(ref msg) if msg.contains("Quota exceeded")));

        server.await.expect("server join");
    }

    #[tokio::test]
    async fn sync_gateway_models_discovers_dynamic_gpt6_and_merges_known_specs() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let req = read_http_request(&mut socket).await;
            assert!(req.contains("GET /v1/models"));
            assert!(!req.contains("/v1/v1/models"));
            assert!(req
                .to_ascii_lowercase()
                .contains("authorization: bearer sk-noexp-test"));

            let body = r#"{"object":"list","data":[{"id":"gpt-6-luna"},{"id":"gpt-6.1-terra"},{"id":"claude-sonnet-4"},{"id":"gpt-6-luna"}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(resp.as_bytes()).await.expect("write");
        });

        let client = reqwest::Client::new();
        let config = GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1/"),
            api_key: "sk-noexp-test".to_string(),
            ..Default::default()
        };

        let models = sync_gateway_models(&client, &config)
            .await
            .expect("sync models");
        assert_eq!(models.len(), 3);
        assert_eq!(models[0].id, "gpt-6-luna");
        assert!(models[0].tags.iter().any(|t| t == "Fast"));
        assert!((models[0].input_price_per_1k - 0.00006).abs() < 1e-9);
        assert_eq!(models[1].id, "gpt-6.1-terra");
        assert!((models[1].input_price_per_1k - 0.0006).abs() < 1e-9);
        assert_eq!(models[2].id, "claude-sonnet-4");
        assert_eq!(models[2].name, "Claude Sonnet 4");

        // Verify resolve_models_url normalization across URL formats
        assert_eq!(
            resolve_models_url("https://ai.noexp.net"),
            "https://ai.noexp.net/v1/models"
        );
        assert_eq!(
            resolve_models_url("https://ai.noexp.net/v1/"),
            "https://ai.noexp.net/v1/models"
        );
        assert_eq!(
            resolve_models_url("https://ai.noexp.net/v1/chat/completions"),
            "https://ai.noexp.net/v1/models"
        );

        server.await.expect("server join");
    }

    #[tokio::test]
    #[ignore = "Live gateway E2E test; set PRISM_LIVE_E2E_CONFIG=/path/to/config.json and run with --ignored --nocapture"]
    async fn live_gateway_e2e_from_env() {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct LiveE2eConfig {
            gateway_base_url: String,
            api_key: String,
            #[serde(default)]
            username: Option<String>,
            #[serde(default)]
            balance_usd: Option<f64>,
        }

        let cfg_path = std::env::var("PRISM_LIVE_E2E_CONFIG")
            .expect("PRISM_LIVE_E2E_CONFIG env var must point to a JSON file");
        let raw_json = std::fs::read_to_string(&cfg_path).expect("read PRISM_LIVE_E2E_CONFIG");
        let live: LiveE2eConfig =
            serde_json::from_str(&raw_json).expect("parse PRISM_LIVE_E2E_CONFIG JSON");
        assert!(
            !live.api_key.trim().is_empty(),
            "Live E2E config apiKey must not be empty"
        );

        let initial_balance = live.balance_usd.unwrap_or(2.0);
        let store = Arc::new(SqliteStore::open_in_memory().expect("open sqlite"));
        let tree = Arc::new(TreeEngine::new((*store).clone()));
        let browser: Arc<dyn BrowserDriver> = Arc::new(MockBrowserDriver::default());
        let approvals = Arc::new(ApprovalGate::new());
        let ssh = Arc::new(SshManager::new(
            Arc::clone(&store),
            Arc::new(MockSshExecutor::new()),
        ));
        let runner = HarnessRunner::with_tools(
            Arc::clone(&store),
            Arc::clone(&tree),
            browser,
            approvals,
            ssh,
        );

        // 1. Save real gateway config in SQLite
        let config = GlobalConfig {
            gateway_base_url: live.gateway_base_url.clone(),
            api_key: live.api_key.clone(),
            global_user_rules: "Respond concisely in 1-2 sentences.".to_string(),
            balance_usd: initial_balance,
            default_model: "gpt-6-luna".to_string(),
            max_self_heal_retries: 2,
        };
        let saved_cfg = store.save_config(&config).expect("save_config");
        assert_eq!(saved_cfg.gateway_base_url, live.gateway_base_url.trim());

        // 2. Live GET /v1/models discovery
        let t_sync = Instant::now();
        let models = sync_gateway_models(runner.client(), &saved_cfg)
            .await
            .expect("sync_gateway_models live");
        let sync_ms = t_sync.elapsed().as_millis();
        let model_ids: Vec<String> = models.iter().map(|m| m.id.clone()).collect();
        println!(
            "[E2E] user={} gateway={} synced {} models in {}ms: {:?}",
            live.username.as_deref().unwrap_or("unknown"),
            saved_cfg.gateway_base_url,
            models.len(),
            sync_ms,
            model_ids
        );
        let primary_model = if model_ids.iter().any(|m| m == "gpt-6-luna") {
            "gpt-6-luna".to_string()
        } else {
            model_ids
                .iter()
                .find(|m| m.to_ascii_lowercase().starts_with("gpt"))
                .cloned()
                .expect("gateway must expose at least one gpt* model")
        };
        let secondary_model = if model_ids.iter().any(|m| m == "gpt-6.1-terra") {
            "gpt-6.1-terra".to_string()
        } else {
            model_ids
                .iter()
                .find(|m| {
                    m.as_str() != primary_model.as_str()
                        && m.to_ascii_lowercase().starts_with("gpt")
                })
                .cloned()
                .unwrap_or_else(|| primary_model.clone())
        };

        // 3. Live enhance_prompt_via_gateway
        let t_enh = Instant::now();
        let enhanced = crate::prompt::enhance_prompt_via_gateway(
            runner.client(),
            &saved_cfg,
            "Explain SQLite WAL mode in Rust",
            None,
        )
        .await
        .expect("enhance_prompt_via_gateway live");
        let enh_ms = t_enh.elapsed().as_millis();
        println!(
            "[E2E] enhance_prompt used_gateway={} ({}ms) len={} preview={:?}",
            enhanced.used_gateway,
            enh_ms,
            enhanced.enhanced_prompt.len(),
            enhanced.enhanced_prompt.chars().take(120).collect::<String>()
        );
        assert!(
            enhanced.used_gateway,
            "enhance_prompt_via_gateway should use live gateway, not local fallback"
        );
        assert!(!enhanced.enhanced_prompt.trim().is_empty());

        // 4. Live streaming chat via spawn_send_message with primary GPT model
        let conv = store
            .create_conversation(
                Some("New Chat".to_string()),
                Some(primary_model.clone()),
                None,
            )
            .expect("create conversation");

        let (done_tx1, done_rx1) = tokio::sync::oneshot::channel::<Result<HarnessDonePayload, String>>();
        let done_tx1_cell = Arc::new(Mutex::new(Some(done_tx1)));
        let delta_chunks1 = Arc::new(AtomicUsize::new(0));
        let delta_chunks1_sink = Arc::clone(&delta_chunks1);
        let sink1: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| match ev {
            HarnessEvent::Delta(_) => {
                delta_chunks1_sink.fetch_add(1, Ordering::SeqCst);
            }
            HarnessEvent::Done(payload) => {
                if let Some(tx) = done_tx1_cell.lock().expect("lock").take() {
                    let _ = tx.send(Ok(payload));
                }
            }
            HarnessEvent::Error(err) if err.terminal => {
                if let Some(tx) = done_tx1_cell.lock().expect("lock").take() {
                    let _ = tx.send(Err(err.message));
                }
            }
            _ => {}
        });

        let t_send = Instant::now();
        let started1 = runner
            .spawn_send_message(
                SendMessageRequest {
                    conversation_id: conv.id.clone(),
                    parent_id: None,
                    content: "Reply in exactly one short sentence: what is 2 + 2 and why is SQLite WAL useful?".to_string(),
                    model: Some(primary_model.clone()),
                    preset_id: None,
                    attachments: vec![],
                    enable_thinking: false,
                    enable_browser: false,
                },
                sink1,
            )
            .expect("spawn_send_message");
        let done1 = tokio::time::timeout(Duration::from_secs(60), done_rx1)
            .await
            .expect("turn 1 timed out")
            .expect("turn 1 channel")
            .expect("turn 1 gateway succeeded");
        let send_ms = t_send.elapsed().as_millis();

        let msg1 = store
            .get_message_node(&started1.assistant_message_id)
            .expect("persisted msg1");
        let chunks1 = delta_chunks1.load(Ordering::SeqCst);
        println!(
            "[E2E] Turn 1 ({}) in {}ms: chunks={} tokens={} (in={} out={}) cost=${:.6} balance=${:.6} content={:?}",
            primary_model,
            send_ms,
            chunks1,
            done1.usage.total_tokens,
            done1.usage.prompt_tokens,
            done1.usage.completion_tokens,
            done1.usage.cost_usd,
            done1.balance_usd,
            msg1.content.chars().take(160).collect::<String>()
        );
        assert!(chunks1 > 0, "expected streamed harness:delta chunks");
        assert!(!msg1.content.trim().is_empty(), "persisted reply must be non-empty");
        assert!(done1.usage.total_tokens > 0, "expected total_tokens > 0");
        assert!(
            done1.balance_usd < initial_balance,
            "expected balance deducted from {} -> {}",
            initial_balance,
            done1.balance_usd
        );

        let updated_conv = store.get_conversation(&conv.id).expect("updated conv");
        assert_ne!(updated_conv.title, "New Chat", "auto-title should trigger");

        // 5. In-place sibling model switch via spawn_retry_message to secondary GPT model
        let (done_tx2, done_rx2) = tokio::sync::oneshot::channel::<Result<HarnessDonePayload, String>>();
        let done_tx2_cell = Arc::new(Mutex::new(Some(done_tx2)));
        let delta_chunks2 = Arc::new(AtomicUsize::new(0));
        let delta_chunks2_sink = Arc::clone(&delta_chunks2);
        let sink2: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| match ev {
            HarnessEvent::Delta(_) => {
                delta_chunks2_sink.fetch_add(1, Ordering::SeqCst);
            }
            HarnessEvent::Done(payload) => {
                if let Some(tx) = done_tx2_cell.lock().expect("lock").take() {
                    let _ = tx.send(Ok(payload));
                }
            }
            HarnessEvent::Error(err) if err.terminal => {
                if let Some(tx) = done_tx2_cell.lock().expect("lock").take() {
                    let _ = tx.send(Err(err.message));
                }
            }
            _ => {}
        });

        let t_retry = Instant::now();
        let started2 = runner
            .spawn_retry_message(
                RetryMessageRequest {
                    conversation_id: conv.id.clone(),
                    target_assistant_id: started1.assistant_message_id.clone(),
                    model: secondary_model.clone(),
                    enable_thinking: false,
                    enable_browser: false,
                },
                sink2,
            )
            .expect("spawn_retry_message");
        let done2 = tokio::time::timeout(Duration::from_secs(60), done_rx2)
            .await
            .expect("turn 2 timed out")
            .expect("turn 2 channel")
            .expect("turn 2 gateway succeeded");
        let retry_ms = t_retry.elapsed().as_millis();

        let msg2 = store
            .get_message_node(&started2.assistant_message_id)
            .expect("persisted msg2");
        let chunks2 = delta_chunks2.load(Ordering::SeqCst);
        println!(
            "[E2E] Turn 2 sibling ({}) in {}ms: chunks={} tokens={} cost=${:.6} balance=${:.6} content={:?}",
            secondary_model,
            retry_ms,
            chunks2,
            done2.usage.total_tokens,
            done2.usage.cost_usd,
            done2.balance_usd,
            msg2.content.chars().take(160).collect::<String>()
        );
        assert!(chunks2 > 0);
        assert!(!msg2.content.trim().is_empty());
        assert!(done2.usage.total_tokens > 0);
        assert!(done2.balance_usd <= done1.balance_usd);

        // Verify < 1/2 > sibling branch tree, switch_branch, fork_conversation, mute, and compact
        let user_msg_id = started1.user_message_id.expect("user_message_id");
        let view_after_retry = tree.get_tree_view(&conv.id).expect("tree view");
        let parent_node = view_after_retry.nodes.get(&user_msg_id).expect("user parent");
        assert_eq!(parent_node.children_ids.len(), 2, "expected < 1/2 > sibling branches");
        assert_eq!(
            parent_node.active_child_id.as_deref(),
            Some(started2.assistant_message_id.as_str())
        );

        let switched = tree
            .switch_branch(&conv.id, &user_msg_id, &started1.assistant_message_id)
            .expect("switch_branch back to 1/2");
        assert_eq!(
            switched.active_path.last().map(|n| n.id.as_str()),
            Some(started1.assistant_message_id.as_str())
        );

        let forked = tree
            .fork_conversation(&conv.id, &started1.assistant_message_id)
            .expect("fork_conversation");
        let forked_view = tree.get_tree_view(&forked.id).expect("forked view");
        assert_eq!(forked_view.active_path.len(), 2);

        let budget_muted = tree
            .set_message_muted(&conv.id, &started1.assistant_message_id, true)
            .expect("set_message_muted");
        assert!(budget_muted.muted_saved_tokens > 0);
        let _ = tree
            .set_message_muted(&conv.id, &started1.assistant_message_id, false)
            .expect("unmute");

        let compacted = tree
            .compact_conversation(&conv.id)
            .expect("compact_conversation");
        assert!(
            compacted
                .conversation
                .rolling_summary
                .as_deref()
                .is_some_and(|s| s.contains("## Goal & Constraints")),
            "expected structured rolling summary after compact_conversation"
        );
        println!(
            "[E2E] ALL PASSED: branch <1/2> switch, fork ({}), mute (-{} tok), compact_conversation verified!",
            forked.id, budget_muted.muted_saved_tokens
        );
    }

    #[test]
    fn test_synthesize_model_spec_preserves_display_name_and_billing() {
        let luna = synthesize_model_spec("gpt-6-luna", Some("GPT-6 Luna"), Some("openai"), None);
        assert_eq!(luna.id, "gpt-6-luna");
        assert_eq!(luna.name, "GPT-6 Luna");
        assert_eq!(luna.provider, "openai");
        assert!((luna.billing_multiplier - 0.2).abs() < f64::EPSILON);
        assert!(luna.tags.contains(&"Fast".to_string()));

        let astra =
            synthesize_model_spec("gpt-6.2-astra", Some("GPT-6.2 Astra"), Some("openai"), Some(256_000));
        assert_eq!(astra.name, "GPT-6.2 Astra");
        assert_eq!(astra.context_window, 256_000);
        assert!((astra.billing_multiplier - 2.5).abs() < f64::EPSILON);
    }

    #[tokio::test]
    async fn browser_tool_declarations_and_execution_reject_eval_js() {
        let openai_json = serde_json::to_string(&build_openai_tools(true, false, false))
            .expect("serialize openai tools");
        assert!(
            !openai_json.contains("eval_js"),
            "OpenAI tool declaration must not advertise eval_js"
        );
        let claude_json = serde_json::to_string(&build_claude_tools(true, false, false))
            .expect("serialize claude tools");
        assert!(
            !claude_json.contains("eval_js"),
            "Claude tool declaration must not advertise eval_js"
        );

        let (store, _tree, runner) =
            setup_runner_with_gateway("http://127.0.0.1:1/v1".to_string(), 0, 10.0);
        let conv = store
            .create_conversation(Some("S-03 Test".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv");
        let (cancel_tx, cancel_rx) = watch::channel(false);
        let _keep_tx = cancel_tx;
        let mut prepared = PreparedRun {
            run_id: "run-s03".to_string(),
            conversation_id: conv.id,
            assistant_message_id: "msg-s03".to_string(),
            model_id: "gpt-4.1".to_string(),
            preset_id: None,
            enable_thinking: false,
            enable_browser: true,
            cancel_rx,
        };
        let tc = ToolCallRequest {
            id: "call_eval_1".to_string(),
            name: "ego_browser_run".to_string(),
            arguments: r#"{"actions":[{"type":"eval_js","script":"document.title"}]}"#.to_string(),
        };
        let events = Arc::new(Mutex::new(Vec::<HarnessEvent>::new()));
        let events_clone = Arc::clone(&events);
        let sink = move |ev: HarnessEvent| {
            events_clone.lock().unwrap().push(ev);
        };

        let res = runner.run_browser_tool(&tc, &mut prepared, &sink).await;
        match res {
            Err(AppError::InvalidInput(_)) => {}
            Err(other) => panic!("expected AppError::InvalidInput, got {other:?}"),
            Ok(_) => panic!("run_browser_tool must reject eval_js"),
        }
        assert!(
            events.lock().unwrap().is_empty(),
            "rejected eval_js must not allocate space or emit approval events"
        );
    }

    #[tokio::test]
    async fn early_return_error_paths_always_emit_terminal_error_and_failed_phase() {
        // Case 1: Pre-compile DB failure (`get_tree_view` fails after prepare because conversation was deleted).
        let (store, _tree, runner) =
            setup_runner_with_gateway("http://127.0.0.1:1/v1".to_string(), 0, 10.0);
        let conv = store
            .create_conversation(Some("R-01 Pre-Compile".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv");
        let (_started, prepared) = runner
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv.id.clone(),
                parent_id: None,
                content: "hello".to_string(),
                model: Some("gpt-4.1".to_string()),
                preset_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
            })
            .expect("prepare");
        store.delete_conversation(&conv.id).expect("delete conv");

        let events = Arc::new(Mutex::new(Vec::<HarnessEvent>::new()));
        let events_clone = Arc::clone(&events);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
            events_clone.lock().unwrap().push(ev);
        });

        let err = runner
            .execute_run(prepared, sink)
            .await
            .expect_err("deleted conversation must fail execute_run");
        assert!(matches!(err, AppError::NotFound(_)));

        let recorded = events.lock().unwrap().clone();
        let terminal_errors = recorded
            .iter()
            .filter(|ev| matches!(ev, HarnessEvent::Error(p) if p.terminal))
            .count();
        let failed_phases = recorded
            .iter()
            .filter(|ev| matches!(ev, HarnessEvent::Phase(p) if p.phase == HarnessPhase::Failed))
            .count();
        assert_eq!(
            terminal_errors, 1,
            "pre-compile early error must emit exactly one terminal Error event"
        );
        assert_eq!(
            failed_phases, 1,
            "pre-compile early error must emit exactly one Failed Phase event"
        );
        assert!(
            matches!(
                recorded.last(),
                Some(HarnessEvent::Phase(p)) if p.phase == HarnessPhase::Failed
            ),
            "Failed phase must be the final event emitted on early failure"
        );

        // Case 2: `finalize_completed` failure when conversation is deleted mid-stream.
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (store2, _tree2, runner2) =
            setup_runner_with_gateway(format!("http://{addr}/v1"), 0, 10.0);
        let conv2 = store2
            .create_conversation(Some("R-01 Finalize".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv2");
        let (_started2, prepared2) = runner2
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv2.id.clone(),
                parent_id: None,
                content: "stream then disappear".to_string(),
                model: Some("gpt-4.1".to_string()),
                preset_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
            })
            .expect("prepare2");

        let store2_for_server = Arc::clone(&store2);
        let conv2_id_for_server = conv2.id.clone();
        let server_task = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let _req = read_http_request(&mut socket).await;
            // Delete conversation mid-stream so finalize_completed's DB update fails via `?`.
            store2_for_server
                .delete_conversation(&conv2_id_for_server)
                .expect("delete conv2 mid-stream");
            let sse_body = concat!(
                "data: {\"choices\":[{\"delta\":{\"content\":\"partial ok\"}}]}\n\n",
                "data: [DONE]\n\n"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                sse_body.len(),
                sse_body
            );
            socket.write_all(resp.as_bytes()).await.expect("write sse");
        });

        let events2 = Arc::new(Mutex::new(Vec::<HarnessEvent>::new()));
        let events2_clone = Arc::clone(&events2);
        let sink2: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
            events2_clone.lock().unwrap().push(ev);
        });

        let err2 = runner2
            .execute_run(prepared2, sink2)
            .await
            .expect_err("finalize_completed DB failure must return Err");
        server_task.await.expect("server task");
        assert!(matches!(err2, AppError::NotFound(_)));

        let recorded2 = events2.lock().unwrap().clone();
        assert_eq!(
            recorded2
                .iter()
                .filter(|ev| matches!(ev, HarnessEvent::Error(p) if p.terminal))
                .count(),
            1,
            "finalize_completed error must emit exactly one terminal Error event"
        );
        assert!(
            matches!(
                recorded2.last(),
                Some(HarnessEvent::Phase(p)) if p.phase == HarnessPhase::Failed
            ),
            "finalize_completed error must end with Failed phase"
        );

        // Case 3: Already-handled error (empty API key) must not duplicate terminal events.
        let (store3, _tree3, runner3) =
            setup_runner_with_gateway("http://127.0.0.1:1/v1".to_string(), 0, 10.0);
        let mut cfg3 = store3.get_config().expect("cfg3");
        cfg3.api_key = String::new();
        store3.save_config(&cfg3).expect("save cfg3");
        let conv3 = store3
            .create_conversation(Some("R-01 NoDup".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv3");
        let (_started3, prepared3) = runner3
            .prepare_send_message(&SendMessageRequest {
                conversation_id: conv3.id,
                parent_id: None,
                content: "hi".to_string(),
                model: Some("gpt-4.1".to_string()),
                preset_id: None,
                attachments: Vec::new(),
                enable_thinking: false,
                enable_browser: false,
            })
            .expect("prepare3");
        let events3 = Arc::new(Mutex::new(Vec::<HarnessEvent>::new()));
        let events3_clone = Arc::clone(&events3);
        let sink3: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
            events3_clone.lock().unwrap().push(ev);
        });
        let _ = runner3
            .execute_run(prepared3, sink3)
            .await
            .expect_err("empty key must fail");
        let recorded3 = events3.lock().unwrap().clone();
        assert_eq!(
            recorded3
                .iter()
                .filter(|ev| matches!(ev, HarnessEvent::Error(p) if p.terminal))
                .count(),
            1,
            "handled error must not emit duplicate terminal Error events"
        );
        assert_eq!(
            recorded3
                .iter()
                .filter(|ev| matches!(ev, HarnessEvent::Phase(p) if p.phase == HarnessPhase::Failed))
                .count(),
            1,
            "handled error must not emit duplicate Failed Phase events"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn spawn_send_message_defers_fast_fail_terminal_events_past_return() {
        let (store, _tree, runner) =
            setup_runner_with_gateway("http://127.0.0.1:1/v1".to_string(), 0, 10.0);
        let mut cfg = store.get_config().expect("cfg");
        cfg.api_key = String::new();
        store.save_config(&cfg).expect("save empty api_key");
        let conv = store
            .create_conversation(Some("R-01 Spawn Defer".to_string()), Some("gpt-4.1".to_string()), None)
            .expect("conv");

        let events = Arc::new(Mutex::new(Vec::<HarnessEvent>::new()));
        let terminal_notify = Arc::new(tokio::sync::Notify::new());
        let events_clone = Arc::clone(&events);
        let notify_clone = Arc::clone(&terminal_notify);
        let sink: Arc<dyn EventSink> = Arc::new(move |ev: HarnessEvent| {
            let is_failed =
                matches!(&ev, HarnessEvent::Phase(p) if p.phase == HarnessPhase::Failed);
            events_clone.lock().unwrap().push(ev);
            if is_failed {
                notify_clone.notify_one();
            }
        });

        let started = runner
            .spawn_send_message(
                SendMessageRequest {
                    conversation_id: conv.id,
                    parent_id: None,
                    content: "trigger fast fail".to_string(),
                    model: Some("gpt-4.1".to_string()),
                    preset_id: None,
                    attachments: Vec::new(),
                    enable_thinking: false,
                    enable_browser: false,
                },
                sink,
            )
            .expect("spawn_send_message should return RunStartedResponse");

        // Simulate IPC response marshalling/delivery window on the caller thread before
        // the frontend sets `activeRunId = started.runId`.
        std::thread::sleep(Duration::from_millis(2));
        {
            let immediate = events.lock().unwrap();
            assert!(
                !immediate.iter().any(|ev| {
                    matches!(ev, HarnessEvent::Error(p) if p.terminal)
                        || matches!(ev, HarnessEvent::Phase(p) if p.phase == HarnessPhase::Failed)
                }),
                "spawn_send_message must defer fast-fail terminal events until after RunStartedResponse returns"
            );
        }

        tokio::time::timeout(Duration::from_secs(2), terminal_notify.notified())
            .await
            .expect("terminal Failed phase must arrive asynchronously");

        let recorded = events.lock().unwrap().clone();
        assert_eq!(
            recorded
                .iter()
                .filter(|ev| matches!(ev, HarnessEvent::Error(p) if p.terminal && p.run_id == started.run_id))
                .count(),
            1,
            "must emit exactly one terminal Error event for the spawned run"
        );
        assert_eq!(
            recorded
                .iter()
                .filter(|ev| matches!(ev, HarnessEvent::Phase(p) if p.phase == HarnessPhase::Failed && p.run_id == started.run_id))
                .count(),
            1,
            "must emit exactly one Failed Phase event for the spawned run"
        );
        assert!(
            matches!(
                recorded.last(),
                Some(HarnessEvent::Phase(p)) if p.phase == HarnessPhase::Failed && p.run_id == started.run_id
            ),
            "Failed phase must be the final event emitted for the spawned run"
        );
    }
}

//! 职责：定义跨全工作区共享的运行事件（`RunEvent`）、阶段/计量载荷与模型流契约。
//! 边界与依赖：归属 `crates/kernel`，仅依赖同 crate 基础类型与 `serde`/`ts-rs`。
//! 核心不变量/约束：事件标签单源宏展开（`GOV-028`）；`MAX_HONORED_RETRY_AFTER == 120s`；`RunEvent::seq` 与 `RunPhase::is_terminal` 语义见 `run_phase_formal_tests.rs`。
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
//! (`GatewayReportedUsage::context_tokens` follows `calculateContextTokens` in
//! `packages/coding-agent/src/core/compaction/compaction.ts`; the compaction start and end
//! events follow `compaction_start` / `compaction_end` in
//! `packages/coding-agent/src/core/agent-session.ts`.)

#![allow(unexpected_cfgs)]

use crate::error::{AppError, AppResult, ErrorClass};
use crate::group::GroupRoundPayload;
use crate::types::{
    AskRequest, BackgroundTaskInfo, BrowserSpaceState, GlobalConfig, MemoryEntry,
    MessageQueueSnapshot, ReasoningEffort, RunPhase, SshHostSummary, TokenBudget, TokenUsage,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunPhasePayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub phase: RunPhase,
    pub detail: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub seq: Option<u64>,
    #[serde(default)]
    pub terminal: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunDeltaPayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub delta: String,
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub seq: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunAttemptResetPayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub turn: u32,
    pub attempt: u32,
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub seq: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunDonePayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub usage: Option<TokenUsage>,
    pub budget: TokenBudget,
    #[ts(optional = nullable, type = "number | null")]
    pub reasoning_duration_ms: Option<u64>,
    #[serde(default)]
    pub grounding_warnings: Vec<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub seq: Option<u64>,
    #[serde(default)]
    pub terminal: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunErrorPayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub message: String,
    pub retry_attempt: Option<u32>,
    pub terminal: bool,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub error_code: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub source_file: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub source_line: Option<u32>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub module_path: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub seq: Option<u64>,
    #[serde(skip)]
    #[ts(skip)]
    pub error_class: Option<ErrorClass>, // in-process retry classification, not on the wire
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AskResolvedPayload {
    pub request_id: String,
    pub approved: bool,
    pub note: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRememberedPayload {
    pub conversation_id: String,
    pub entry: MemoryEntry,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TerminalStreamChunkPayload {
    pub exec_id: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub conversation_id: Option<String>,
    pub stream: String,
    pub chunk: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunUsagePayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub turn: u32,
    #[ts(optional = nullable, type = "number | null")]
    pub input_tokens: Option<u64>,
    #[ts(optional = nullable, type = "number | null")]
    pub output_tokens: Option<u64>,
    #[ts(optional = nullable, type = "number | null")]
    pub context_tokens: Option<u64>,
    #[ts(optional = nullable, type = "number | null")]
    pub context_window: Option<u64>,
    /// The context size above which this conversation's model compacts on its own
    /// (`CompactionSettings::threshold`); `None` when the window is unknown or automatic
    /// compaction is off.
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub compaction_threshold: Option<u64>,
    #[ts(optional = nullable, type = "number | null")]
    pub conversation_input_tokens: Option<u64>,
    #[ts(optional = nullable, type = "number | null")]
    pub conversation_output_tokens: Option<u64>,
    #[serde(default)]
    #[ts(optional = nullable, type = "number | null")]
    pub seq: Option<u64>,
}
/// A desktop (computer use) operation started (`active`) or ended; drives the visible indicator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ComputerControlPayload {
    #[ts(optional = nullable)]
    pub run_id: Option<String>,
    pub conversation_id: String,
    pub active: bool,
    pub action: String,
    #[ts(optional = nullable)]
    pub app: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConversationTitleUpdatedPayload {
    pub conversation_id: String,
    pub title: String,
    pub needs_refinement: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConversationWorkspaceCreatedPayload {
    pub conversation_id: String,
    pub workspace_root: String,
}

/// Why a compaction ran (pi `compaction_start.reason`, CTX-UX-01).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CompactionReason {
    /// `/compact [instructions]` in the Composer or the compact button.
    Manual,
    /// The context passed the window minus the reserve (`should_compact`).
    Threshold,
    /// The gateway refused the request as too large, or reported more input than the window.
    Overflow,
}

/// How a compaction ended (pi `compaction_end`: a result, `aborted`, or `errorMessage`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CompactionOutcome {
    Compacted,
    /// Every message was among the ones kept verbatim; no summary was requested or saved.
    NothingToCompact,
    Cancelled,
    Failed,
}

/// A compaction of `conversation_id` started; `run_id` is set when a run compacts its own
/// context (before a request, after a tool batch, after an overflow, or after the run).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CompactionStartPayload {
    pub conversation_id: String,
    #[ts(optional = nullable)]
    pub run_id: Option<String>,
    pub reason: CompactionReason,
    /// When it compacts, the run sends its refused request again (overflow recovery); false
    /// for every other compaction, including the one after a run that overflowed silently.
    pub will_retry: bool,
}

/// The compaction announced by the matching `compaction:start` ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct CompactionEndPayload {
    pub conversation_id: String,
    #[ts(optional = nullable)]
    pub run_id: Option<String>,
    pub reason: CompactionReason,
    pub outcome: CompactionOutcome,
    /// How far the conversation's stored context fell (its budget before minus after); `None`
    /// unless compacted, or when either budget could not be read.
    #[ts(optional = nullable, type = "number | null")]
    pub saved_tokens: Option<u32>,
    /// The run sends its request again on the compacted context (overflow recovery).
    pub will_retry: bool,
    #[ts(optional = nullable)]
    pub error_code: Option<String>,
    #[ts(optional = nullable)]
    pub message: Option<String>,
}

/// Where a NOEXP sign-in stands (ACCT-SIGNIN-01). `Done`, `Declined`, `Cancelled`, `TimedOut`
/// and `Failed` end the sign-in; the cancel family (`Declined`, `Cancelled`) is not an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SignInPhase {
    Opening,
    WaitingBrowser,
    Exchanging,
    SettingUp,
    Done,
    Declined,
    Cancelled,
    TimedOut,
    Failed,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AccountSignInPayload {
    pub login_id: String,
    pub phase: SignInPhase,
    /// The `ACC-…` code of a `TimedOut` or `Failed` sign-in; never a gateway message.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub error_code: Option<String>,
}

/// Lifecycle phase of a single `pi` tool execution surfaced to the chat stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ToolExecutionPhase {
    Start,
    Update,
    End,
}

/// Real-time tool execution event (`run:tool_execution`) emitted unsequenced during a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunToolExecutionPayload {
    pub run_id: String,
    pub conversation_id: String,
    pub message_id: String,
    pub tool_call_id: String,
    pub tool_name: String,
    pub phase: ToolExecutionPhase,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub arguments_json: Option<String>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub output: Option<String>,
    #[serde(default)]
    pub is_error: bool,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub diff: Option<String>,
}

/// Declares `RunEvent` so each wire tag is written once: serde's `event` tag (HTTP/SSE shell)
/// and `event_name()` (what Tauri emits) expand from the same literal (GOV-028).
macro_rules! run_events {
    ($($tag:tt => $variant:ident($payload:ty),)*) => {
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(tag = "event", content = "payload")]
        pub enum RunEvent { $(#[serde(rename = $tag)] $variant($payload),)* }
        impl RunEvent {
            pub fn event_name(&self) -> &'static str { match self { $(Self::$variant(_) => $tag,)* } }
            pub fn payload_json(&self) -> AppResult<Value> { Ok(match self { $(Self::$variant(p) => serde_json::to_value(p)?,)* }) }
        }
    };
}
run_events! {
    "run:phase" => Phase(RunPhasePayload),
    "run:reasoning" => Reasoning(RunDeltaPayload),
    "run:delta" => Delta(RunDeltaPayload),
    "run:attempt_reset" => AttemptReset(RunAttemptResetPayload),
    "run:done" => Done(RunDonePayload),
    "run:error" => Error(RunErrorPayload),
    "ask:required" => AskRequired(AskRequest),
    "ask:resolved" => AskResolved(AskResolvedPayload),
    "browser:space_updated" => BrowserSpaceUpdated(BrowserSpaceState),
    "ssh:status_updated" => SshStatusUpdated(SshHostSummary),
    "memory:remembered" => MemoryRemembered(MemoryRememberedPayload),
    "background:task_updated" => BackgroundTaskUpdated(BackgroundTaskInfo),
    "terminal:stream_chunk" => TerminalStreamChunk(TerminalStreamChunkPayload),
    "queue:updated" => QueueUpdated(MessageQueueSnapshot),
    "run:usage" => UsageUpdate(RunUsagePayload),
    "conversation:title_updated" => ConversationTitleUpdated(ConversationTitleUpdatedPayload),
    "conversation:workspace_created" => ConversationWorkspaceCreated(ConversationWorkspaceCreatedPayload),
    "computer:control" => ComputerControl(ComputerControlPayload),
    "group:round" => GroupRound(GroupRoundPayload),
    "compaction:start" => CompactionStart(CompactionStartPayload),
    "compaction:end" => CompactionEnd(CompactionEndPayload),
    "account:sign_in" => AccountSignIn(AccountSignInPayload),
    "run:tool_execution" => ToolExecution(RunToolExecutionPayload),
}

impl RunEvent {
    fn run_meta(&self) -> Option<(&str, Option<u64>)> {
        match self {
            Self::Phase(p) => Some((p.run_id.as_str(), p.seq)),
            Self::Reasoning(p) | Self::Delta(p) => Some((p.run_id.as_str(), p.seq)),
            Self::AttemptReset(p) => Some((p.run_id.as_str(), p.seq)),
            Self::Done(p) => Some((p.run_id.as_str(), p.seq)),
            Self::Error(p) => Some((p.run_id.as_str(), p.seq)),
            Self::UsageUpdate(p) => Some((p.run_id.as_str(), p.seq)),
            Self::AskRequired(_)
            | Self::AskResolved(_)
            | Self::BrowserSpaceUpdated(_)
            | Self::SshStatusUpdated(_)
            | Self::MemoryRemembered(_)
            | Self::BackgroundTaskUpdated(_)
            | Self::TerminalStreamChunk(_)
            | Self::QueueUpdated(_)
            | Self::ConversationTitleUpdated(_)
            | Self::ConversationWorkspaceCreated(_)
            | Self::ComputerControl(_)
            | Self::GroupRound(_)
            | Self::CompactionStart(_)
            | Self::CompactionEnd(_)
            | Self::AccountSignIn(_)
            | Self::ToolExecution(_) => None,
        }
    }
    pub fn run_id(&self) -> Option<&str> {
        self.run_meta().map(|(id, _)| id)
    }
    pub fn seq(&self) -> Option<u64> {
        self.run_meta().and_then(|(_, s)| s)
    }
}

/// Sink abstraction decoupling `core` and `app` from both Tauri and HTTP shells.
pub trait EventSink: Send + Sync {
    fn emit(&self, event: RunEvent);
}
impl<F: Fn(RunEvent) + Send + Sync> EventSink for F {
    fn emit(&self, event: RunEvent) {
        (self)(event);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshRawOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GatewayReportedUsage {
    pub prompt_tokens: Option<u32>,
    pub completion_tokens: Option<u32>,
    pub total_tokens: Option<u32>,
    /// `input_tokens_details.cached_tokens`: the part of `prompt_tokens` read from the cache.
    pub cached_tokens: Option<u32>,
    /// `output_tokens_details.reasoning_tokens`: the part of `completion_tokens` spent reasoning.
    pub reasoning_tokens: Option<u32>,
}
impl GatewayReportedUsage {
    pub const ZERO: Self = Self {
        prompt_tokens: Some(0),
        completion_tokens: Some(0),
        total_tokens: Some(0),
        cached_tokens: Some(0),
        reasoning_tokens: Some(0),
    };
    /// Sums two requests; a figure either request did not report becomes unknown.
    pub fn accumulate(&mut self, other: Self) {
        fn sum(left: Option<u32>, right: Option<u32>) -> Option<u32> {
            left.zip(right)
                .map(|(left, right)| left.saturating_add(right))
        }
        self.prompt_tokens = sum(self.prompt_tokens, other.prompt_tokens);
        self.completion_tokens = sum(self.completion_tokens, other.completion_tokens);
        self.total_tokens = sum(self.total_tokens, other.total_tokens);
        self.cached_tokens = sum(self.cached_tokens, other.cached_tokens);
        self.reasoning_tokens = sum(self.reasoning_tokens, other.reasoning_tokens);
    }
    /// The context this request leaves behind, as pi's `calculateContextTokens` reads it: the
    /// reported total, else input plus output; `None` when the gateway reported neither.
    pub fn context_tokens(&self) -> Option<u32> {
        let parts = self
            .prompt_tokens
            .unwrap_or(0)
            .saturating_add(self.completion_tokens.unwrap_or(0));
        self.total_tokens
            .filter(|total| *total > 0)
            .or((parts > 0).then_some(parts))
    }
}
/// Whether a model request carried `prompt_cache_key` (CTX-CACHE-01, pi `prompt_cache_key =
/// sessionId`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PromptCacheKey {
    /// The caller asked for no key: sub-runs, side tasks and the group moderator.
    #[default]
    NotSent,
    Sent,
    /// The gateway refused a request carrying the key, so the client stopped sending it.
    Rejected,
}
/// The prompt cache figures of the conversation's last recorded request, shown in the budget
/// drawer (CTX-CACHE-01). `None` figures were not reported by the gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LastRequestCache {
    #[ts(type = "number | null")]
    pub input_tokens: Option<u32>,
    #[ts(type = "number | null")]
    pub cached_tokens: Option<u32>,
    pub cache_key: PromptCacheKey,
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolCallRequest {
    pub id: String,
    pub name: String,
    pub arguments: String,
}
/// The code of a model request the gateway refused because its input is larger than the
/// model's context window (CTX-OVF-01, pi `isContextOverflow`). The gateway client classifies it;
/// the run engine compacts once and retries once on it.
pub const CONTEXT_OVERFLOW_CODE: &str = "NET-018";
/// The longest gateway `Retry-After` the run engine waits for before retrying an attempt. The
/// gateway client also uses it to tell a short rate limit (retried) from a used-up usage window
/// that resets later (not retried, GWA-ERR-01).
pub const MAX_HONORED_RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(120);
#[derive(Debug)]
pub struct StreamAttemptError {
    pub error: AppError,
    pub retryable: bool,
    /// Set when the gateway returned an unsuccessful HTTP status or a protocol error envelope.
    pub upstream_response_class: Option<ErrorClass>,
    pub retry_after: Option<std::time::Duration>, // the gateway's own Retry-After; the run engine caps it
    pub partial_content: String,
    pub partial_reasoning: String,
}
#[derive(Debug, Clone)]
pub struct StreamAttemptOutput {
    pub content: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCallRequest>,
    /// The usage of every request behind this reply, summed; a continued reply sums several.
    pub reported_usage: GatewayReportedUsage,
    /// Each request's own usage, in the order sent: one entry, or more when the reply was
    /// continued after the output limit (OUT-CONT-01). Every continuation resends the whole
    /// context, so the last entry, not the sum, measures it (CTX-ACCT-01).
    pub request_usages: Vec<GatewayReportedUsage>,
    pub cancelled: bool,
    pub output_limited: bool,
    pub responses_output: Vec<Value>,
    /// pi's silent overflow: the gateway answered, but reported more input tokens for the last
    /// request than the model's published window holds, so it may have dropped part of it.
    pub context_overflow: bool,
    /// Whether the last request carried `prompt_cache_key`.
    pub prompt_cache_key: PromptCacheKey,
}
pub struct ModelStreamRequest<'a> {
    pub directory_wait: std::time::Duration,
    pub config: &'a GlobalConfig,
    /// The directory model the Responses request names.
    pub model: &'a str,
    pub instructions: &'a str,
    pub input: std::borrow::Cow<'a, [Value]>,
    pub tools: &'a [Value],
    pub reasoning_effort: ReasoningEffort,
    pub on_accepted: Option<&'a (dyn Fn() -> AppResult<()> + Send + Sync)>,
    pub on_notice: Option<&'a (dyn Fn(&'static str, &'static str) + Send + Sync)>,
    /// Sent as `prompt_cache_key` (cut to 64 characters) so the gateway can route requests that
    /// share a prefix to the same cache: the conversation id for a conversation's own requests.
    pub prompt_cache_key: Option<&'a str>,
}

impl<'a> ModelStreamRequest<'a> {
    /// A side-task request (titles, compaction, prompt text, commit messages, branch names) on the
    /// fixed default model, as the glossary's auxiliary generation task defines.
    pub fn auxiliary(config: &'a GlobalConfig, instructions: &'a str, prompt: &str) -> Self {
        let model = if config.api_key.trim().is_empty() && !config.default_model.trim().is_empty() {
            config.default_model.trim()
        } else {
            crate::types::DEFAULT_MODEL_ID
        };
        Self {
            directory_wait: std::time::Duration::ZERO,
            config,
            model,
            instructions,
            input: vec![
                serde_json::json!({"role":"user","content":[{"type":"input_text","text":prompt}]}),
            ]
            .into(),
            tools: &[],
            reasoning_effort: ReasoningEffort::Default,
            on_accepted: None,
            on_notice: None,
            prompt_cache_key: None,
        }
    }
}

#[cfg(test)]
#[path = "run_phase_formal_tests.rs"]
mod formal_tests;

#[cfg(kani)]
#[path = "run_phase_formal_tests.rs"]
mod formal_kani;

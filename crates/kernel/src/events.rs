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
    "account:sign_in" => AccountSignIn(AccountSignInPayload),
}

impl RunEvent {
    pub fn run_id(&self) -> Option<&str> {
        match self {
            Self::Phase(p) => Some(p.run_id.as_str()),
            Self::Reasoning(p) | Self::Delta(p) => Some(p.run_id.as_str()),
            Self::AttemptReset(p) => Some(p.run_id.as_str()),
            Self::Done(p) => Some(p.run_id.as_str()),
            Self::Error(p) => Some(p.run_id.as_str()),
            Self::UsageUpdate(p) => Some(p.run_id.as_str()),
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
            | Self::AccountSignIn(_) => None,
        }
    }
    pub fn seq(&self) -> Option<u64> {
        match self {
            Self::Phase(p) => p.seq,
            Self::Reasoning(p) | Self::Delta(p) => p.seq,
            Self::AttemptReset(p) => p.seq,
            Self::Done(p) => p.seq,
            Self::Error(p) => p.seq,
            Self::UsageUpdate(p) => p.seq,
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
            | Self::AccountSignIn(_) => None,
        }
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
}
impl GatewayReportedUsage {
    pub const ZERO: Self = Self {
        prompt_tokens: Some(0),
        completion_tokens: Some(0),
        total_tokens: Some(0),
    };
    pub fn accumulate(&mut self, other: Self) {
        self.prompt_tokens = self
            .prompt_tokens
            .zip(other.prompt_tokens)
            .map(|(left, right)| left.saturating_add(right));
        self.completion_tokens = self
            .completion_tokens
            .zip(other.completion_tokens)
            .map(|(left, right)| left.saturating_add(right));
        self.total_tokens = self
            .total_tokens
            .zip(other.total_tokens)
            .map(|(left, right)| left.saturating_add(right));
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolCallRequest {
    pub id: String,
    pub name: String,
    pub arguments: String,
}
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
    pub reported_usage: GatewayReportedUsage,
    pub cancelled: bool,
    pub output_limited: bool,
    pub responses_output: Vec<Value>,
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
}

impl<'a> ModelStreamRequest<'a> {
    /// A side-task request (titles, compaction, prompt text, commit messages, branch names) on the
    /// fixed default model, as the glossary's auxiliary generation task defines.
    pub fn auxiliary(config: &'a GlobalConfig, instructions: &'a str, prompt: &str) -> Self {
        Self {
            directory_wait: std::time::Duration::ZERO,
            config,
            model: crate::types::DEFAULT_MODEL_ID,
            instructions,
            input: vec![
                serde_json::json!({"role":"user","content":[{"type":"input_text","text":prompt}]}),
            ]
            .into(),
            tools: &[],
            reasoning_effort: ReasoningEffort::Default,
            on_accepted: None,
            on_notice: None,
        }
    }
}

pub mod error;
pub mod events;
pub mod ports;
pub mod secret;
pub mod text;
pub mod trace;
pub mod types;

pub use error::{AppError, AppErrorPayload, AppResult, ErrorClass};
pub use events::{
    Command, EventSink, GatewayReportedUsage, HarnessAttemptResetPayload, HarnessDeltaPayload,
    HarnessDonePayload, HarnessErrorPayload, HarnessEvent, HarnessPhasePayload,
    HitlApprovalResolvedPayload, ModelStreamRequest, SshRawOutput, StreamAttemptError,
    StreamAttemptOutput, ToolCallRequest, EVENT_BROWSER_SPACE_UPDATED, EVENT_HARNESS_ATTEMPT_RESET,
    EVENT_HARNESS_DELTA, EVENT_HARNESS_DONE, EVENT_HARNESS_ERROR, EVENT_HARNESS_PHASE,
    EVENT_HARNESS_REASONING, EVENT_HITL_APPROVAL_REQUIRED, EVENT_HITL_APPROVAL_RESOLVED,
    EVENT_SSH_STATUS_UPDATED,
};
pub use ports::{
    BrowserDriver, Embedder, HealthProbe, LogSink, MemoryEntry, MemoryStore, ModelClient,
    PluginHost, SshDriver, Store,
};
pub use secret::Secret;
pub use text::{
    calculate_token_budget, calculate_token_budget_with_extras, estimate_message_tokens,
    estimate_tokens, is_claude_provider, known_model_context_window,
    should_use_native_claude_api, DEFAULT_OFFLOAD_INLINE_CHARS,
};
pub use trace::{attempt_span, run_span, tool_span, turn_span, ClientLogEntry, RunTraceEvent};
pub use types::*;

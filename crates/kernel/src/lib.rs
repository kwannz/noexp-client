pub mod error;
pub mod events;
pub mod ports;
pub mod secret;
pub mod text;
pub mod trace;
pub mod types;
pub mod url_policy;

pub use error::{normalize_source_file, AppError, AppErrorPayload, AppResult, ErrorClass};
pub use events::{
    Command, EventSink, GatewayReportedUsage, HarnessAttemptResetPayload, HarnessDeltaPayload,
    HarnessDonePayload, HarnessErrorPayload, HarnessEvent, HarnessPhasePayload,
    HitlApprovalResolvedPayload, MemoryRememberedPayload, ModelStreamRequest, SshRawOutput,
    StreamAttemptError, StreamAttemptOutput, TerminalStreamChunkPayload, ToolCallRequest,
    EVENT_BACKGROUND_TASK_UPDATED, EVENT_BROWSER_SPACE_UPDATED, EVENT_HARNESS_ATTEMPT_RESET,
    EVENT_HARNESS_DELTA, EVENT_HARNESS_DONE, EVENT_HARNESS_ERROR, EVENT_HARNESS_PHASE,
    EVENT_HARNESS_REASONING, EVENT_HITL_APPROVAL_REQUIRED, EVENT_HITL_APPROVAL_RESOLVED,
    EVENT_MEMORY_REMEMBERED, EVENT_SSH_STATUS_UPDATED, EVENT_TERMINAL_STREAM_CHUNK,
};
pub use ports::{
    BrowserDriver, Embedder, HealthProbe, LogSink, MemoryStore, ModelClient, PluginHost, SshDriver,
    Store, WorkspaceHost,
};
pub use secret::Secret;
pub use text::{
    estimate_message_tokens, estimate_tokens, is_claude_provider, known_model_context_window,
    should_use_native_claude_api, DEFAULT_OFFLOAD_INLINE_CHARS,
};
pub use trace::{attempt_span, run_span, tool_span, turn_span, ClientLogEntry, RunTraceEvent};
pub use types::*;
pub use url_policy::{
    check_blocked_host, parse_http_origin, validate_outbound_url, validate_public_http_origin,
    ParsedHttpOrigin,
};

pub mod error;
pub mod events;
pub mod ports;
pub mod secret;
pub mod text;
pub mod trace;
pub mod types;

pub use error::{normalize_source_file, AppError, AppErrorPayload, AppResult, ErrorClass};
pub use events::{
    AskResolvedPayload, Command, ConversationTitleUpdatedPayload, EventSink, GatewayReportedUsage,
    MemoryRememberedPayload, ModelStreamRequest, RunAttemptResetPayload, RunDeltaPayload, RunDonePayload,
    RunErrorPayload, RunEvent, RunPhasePayload, RunUsagePayload, SshRawOutput, StreamAttemptError,
    StreamAttemptOutput, TerminalStreamChunkPayload, ToolCallRequest, EVENT_ASK_REQUIRED, EVENT_ASK_RESOLVED,
    EVENT_BACKGROUND_TASK_UPDATED, EVENT_BROWSER_SPACE_UPDATED, EVENT_CONVERSATION_TITLE_UPDATED,
    EVENT_MEMORY_REMEMBERED, EVENT_QUEUE_UPDATED, EVENT_RUN_ATTEMPT_RESET, EVENT_RUN_DELTA, EVENT_RUN_DONE,
    EVENT_RUN_ERROR, EVENT_RUN_PHASE, EVENT_RUN_REASONING, EVENT_RUN_USAGE, EVENT_SSH_STATUS_UPDATED,
    EVENT_TERMINAL_STREAM_CHUNK,
};
pub use ports::{
    BrowserDriver, Embedder, HealthProbe, LogSink, MemoryStore, ModelClient, PluginHost,
    SandboxAvailability, SecretLastOp, SshDriver, Store, TerminalSandboxPolicy, WorkspaceHost, WorktreeMergeOutcome,
};
pub use secret::Secret;
pub use text::{
    estimate_message_tokens, estimate_tokens, is_claude_provider, is_loopback_gateway_url,
    known_model_context_window, sha256_hex, should_use_native_claude_api,
    DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};
pub use trace::{attempt_span, run_span, tool_span, turn_span, ClientLogEntry, RunTraceEvent};
pub use types::*;

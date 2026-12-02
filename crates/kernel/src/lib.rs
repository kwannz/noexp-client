pub mod computer;
mod env_flag;
pub mod error;
pub mod events;
pub mod ports;
pub mod secret;
pub mod text;
pub mod trace;
pub mod types;
pub mod workspace_files;

pub use computer::*;
pub use env_flag::{env_flag, test_mode};
pub use error::{normalize_source_file, AppError, AppErrorPayload, AppResult, ErrorClass};
pub use events::{
    AskResolvedPayload, Command, ConversationTitleUpdatedPayload, ConversationWorkspaceCreatedPayload, EventSink, GatewayReportedUsage,
    MemoryRememberedPayload, ModelStreamRequest, RunAttemptResetPayload, RunDeltaPayload, RunDonePayload,
    RunErrorPayload, RunEvent, RunPhasePayload, RunUsagePayload, SshRawOutput, StreamAttemptError,
    StreamAttemptOutput, TerminalStreamChunkPayload, ToolCallRequest, EVENT_ASK_REQUIRED, EVENT_ASK_RESOLVED,
    EVENT_BACKGROUND_TASK_UPDATED, EVENT_BROWSER_SPACE_UPDATED, EVENT_CONVERSATION_TITLE_UPDATED, EVENT_CONVERSATION_WORKSPACE_CREATED,
    EVENT_MEMORY_REMEMBERED, EVENT_QUEUE_UPDATED, EVENT_RUN_ATTEMPT_RESET, EVENT_RUN_DELTA, EVENT_RUN_DONE,
    EVENT_RUN_ERROR, EVENT_RUN_PHASE, EVENT_RUN_REASONING, EVENT_RUN_USAGE, EVENT_SSH_STATUS_UPDATED,
    EVENT_TERMINAL_STREAM_CHUNK,
};
pub use ports::{
    BrowserDriver, HealthProbe, LogSink, MemoryStore, ModelClient, PluginHost,
    SandboxAvailability, SecretLastOp, SshDriver, Store, StreamingMessageSnapshot, TerminalSandboxPolicy, WorkspaceHost, WorkspaceProvisionStep, WorktreeMergeOutcome,
};
pub use secret::Secret;
pub use text::{
    calibrated_tokens, context_utilization_pct, estimate_message_tokens, estimate_tokens, message_token_count, path_history_tokens, sha256_hex,
    DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};
pub use trace::{attempt_span, run_span, tool_span, turn_span, ClientLogEntry, RunTraceEvent};
pub use types::*;
pub use workspace_files::{BrowseLocalDirsResult, LocalDirEntry, WorkspaceEntryOp, WorkspaceFileContent, WorkspaceFileEntry};

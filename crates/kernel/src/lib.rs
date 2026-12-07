//! 职责：汇总跨模块共享的契约类型、事件与能力端口。
//! 边界与依赖：仅包含公共数据与接口；实现由各能力模块提供。
//! 核心不变量：共享契约不依赖应用或驱动实现，64 位数值导出为 number。
pub mod account;
pub mod computer;
mod context_settings;
mod effective_context;
pub mod env;
pub mod error;
pub mod events;
pub mod group;
mod mentions;
pub mod model_kind;
pub mod pi;
pub mod ports;
pub mod providers;
mod redact;
mod run_items;
pub mod secret;
pub mod system_skills;
pub mod terminal;
pub mod text;
pub mod trace;
pub mod types;
pub mod workspace_files;

pub use account::*;
pub use computer::*;
pub use context_settings::{CompactionModelOverride, CompactionReserve, CompactionSettings};
pub use effective_context::{
    effective_context, BudgetLayers, ContextEntry, EffectiveContext, ReportedContext,
};
pub use env::home_dir;
pub use error::{normalize_path_separators, AppError, AppErrorPayload, AppResult, ErrorClass};
pub use events::{
    AccountSignInPayload, AskResolvedPayload, CompactionEndPayload, CompactionOutcome,
    CompactionReason, CompactionStartPayload, ComputerControlPayload,
    ConversationTitleUpdatedPayload, ConversationWorkspaceCreatedPayload, EventSink,
    GatewayReportedUsage, LastRequestCache, MemoryRememberedPayload, ModelStreamRequest,
    PromptCacheKey, RunAttemptResetPayload, RunDeltaPayload, RunDonePayload, RunErrorPayload,
    RunEvent, RunPhasePayload, RunToolExecutionPayload, RunUsagePayload, SignInPhase, SshRawOutput,
    StreamAttemptError, StreamAttemptOutput, TerminalStreamChunkPayload, ToolCallRequest,
    ToolExecutionPhase, CONTEXT_OVERFLOW_CODE, MAX_HONORED_RETRY_AFTER,
};
pub use group::*;
pub use mentions::{MentionTarget, WorkspaceMentionIndex};
pub use model_kind::ModelKind;
pub use pi::*;
pub use ports::{
    BrowserDriver, CredentialProvider, HealthProbe, MemoryStore, ModelClient, SandboxAvailability,
    SecretStore, SshDriver, Store, StreamingMessageSnapshot, TerminalSandboxPolicy, WorkspaceHost,
    WorkspaceProvisionStep, WorktreeMergeOutcome,
};
pub use providers::*;
pub use redact::{redact, redact_log_record};
pub use run_items::{
    estimate_response_items_tokens, RunItem, RunItemRecord, RunItemsByMessage, NO_RESULT_PROVIDED,
};
pub use secret::Secret;
pub use system_skills::*;
pub use terminal::*;
pub use text::{
    constant_time_eq, estimate_message_tokens, estimate_tokens, message_token_count, sha256_hex,
    validate_message_attachments, DEFAULT_STORED_OUTPUT_INLINE_CHARS, IMAGE_ATTACHMENT_TOKENS,
};
pub use trace::{ClientLogEntry, RunTraceEvent};
pub use types::*;
pub use workspace_files::{WorkspaceEntryOp, WorkspaceFileEntry, WorktreeCleanupStep};

pub mod history;
pub use history::{HunkDecision, UndoIntent, UndoStage};

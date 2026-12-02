use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;
use crate::computer::{ComputerActionRequest, ComputerScreenshotRequest, ComputerSnapshotRequest};
use crate::error::{AppError, AppResult, ErrorClass};
use crate::trace::ClientLogEntry;
use crate::group::{GroupBot, GroupMessageRequest, GroupRoundPayload};
use crate::types::{
    AskDecision, AskRequest, Attachment, BackgroundTaskInfo, BrowserExecRequest, BrowserSpaceState,
    CapabilityKind, CustomRoleConfig, FeedbackStatus, GlobalConfig, GuardRuleException,
    MemoryEntry, MemorySource, MessageQueueSnapshot, PalaceConfig, PermissionMode, PluginManifest,
    ReasoningEffort, RetryMessageRequest, RunPhase, ScheduleJob, SendMessageRequest, Skill,
    SshExecRequest, SshHostConfig, SshHostSummary, TerminalExecRequest, TodoItem,
    TokenBudget, TokenUsage, UserGuardRule, WorkTaskItem, WorkTaskStatus, WorkflowStage,
    WorkflowState,
};

pub const EVENT_RUN_PHASE: &str = "run:phase";
pub const EVENT_RUN_REASONING: &str = "run:reasoning";
pub const EVENT_RUN_DELTA: &str = "run:delta";
pub const EVENT_RUN_ATTEMPT_RESET: &str = "run:attempt_reset";
pub const EVENT_RUN_DONE: &str = "run:done";
pub const EVENT_RUN_ERROR: &str = "run:error";
pub const EVENT_ASK_REQUIRED: &str = "ask:required";
pub const EVENT_ASK_RESOLVED: &str = "ask:resolved";
pub const EVENT_BROWSER_SPACE_UPDATED: &str = "browser:space_updated";
pub const EVENT_SSH_STATUS_UPDATED: &str = "ssh:status_updated";
pub const EVENT_MEMORY_REMEMBERED: &str = "memory:remembered";
pub const EVENT_BACKGROUND_TASK_UPDATED: &str = "background:task_updated";
pub const EVENT_TERMINAL_STREAM_CHUNK: &str = "terminal:stream_chunk";
pub const EVENT_QUEUE_UPDATED: &str = "queue:updated";
pub const EVENT_RUN_USAGE: &str = "run:usage";
pub const EVENT_GROUP_ROUND: &str = "group:round";
pub const EVENT_CONVERSATION_WORKSPACE_CREATED: &str = "conversation:workspace_created";
pub const EVENT_CONVERSATION_TITLE_UPDATED: &str = "conversation:title_updated";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct RunPhasePayload {
    pub run_id: String, pub conversation_id: String, pub message_id: String,
    pub phase: RunPhase, pub detail: Option<String>,
    #[serde(default)] #[ts(optional = nullable, type = "number | null")] pub seq: Option<u64>,
    #[serde(default)] pub terminal: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct RunDeltaPayload {
    pub run_id: String, pub conversation_id: String, pub message_id: String, pub delta: String,
    #[serde(default)] #[ts(optional = nullable, type = "number | null")] pub seq: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct RunAttemptResetPayload {
    pub run_id: String, pub conversation_id: String, pub message_id: String, pub turn: u32, pub attempt: u32,
    #[serde(default)] #[ts(optional = nullable, type = "number | null")] pub seq: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct RunDonePayload {
    pub run_id: String, pub conversation_id: String, pub message_id: String,
    pub usage: Option<TokenUsage>, pub balance_usd: f64, pub budget: TokenBudget,
    #[ts(optional = nullable, type = "number | null")] pub reasoning_duration_ms: Option<u64>,
    #[serde(default)] pub grounding_warnings: Vec<String>,
    #[serde(default)] #[ts(optional = nullable, type = "number | null")] pub seq: Option<u64>,
    #[serde(default)] pub terminal: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct RunErrorPayload {
    pub run_id: String, pub conversation_id: String, pub message_id: String,
    pub message: String, pub retry_attempt: Option<u32>, pub terminal: bool,
    #[serde(default)] #[ts(optional = nullable)] pub error_code: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub source_file: Option<String>,
    #[serde(default)] #[ts(optional = nullable)] pub source_line: Option<u32>,
    #[serde(default)] #[ts(optional = nullable)] pub module_path: Option<String>,
    #[serde(default)] #[ts(optional = nullable, type = "number | null")] pub seq: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct AskResolvedPayload { pub request_id: String, pub approved: bool, pub note: Option<String> }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct MemoryRememberedPayload { pub conversation_id: String, pub entry: MemoryEntry }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")]
pub struct TerminalStreamChunkPayload {
    pub exec_id: String, #[serde(default)] #[ts(optional = nullable)] pub conversation_id: Option<String>,
    pub stream: String, pub chunk: String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")] pub struct RunUsagePayload { pub run_id: String, pub conversation_id: String, pub message_id: String, pub turn: u32, #[ts(optional = nullable, type = "number | null")] pub input_tokens: Option<u64>, #[ts(optional = nullable, type = "number | null")] pub output_tokens: Option<u64>, #[ts(optional = nullable, type = "number | null")] pub context_tokens: Option<u64>, #[ts(optional = nullable, type = "number | null")] pub context_window: Option<u64>, #[ts(optional = nullable, type = "number | null")] pub conversation_input_tokens: Option<u64>, #[ts(optional = nullable, type = "number | null")] pub conversation_output_tokens: Option<u64>, #[serde(default)] #[ts(optional = nullable, type = "number | null")] pub seq: Option<u64> }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)] #[serde(rename_all = "camelCase")] pub struct ConversationTitleUpdatedPayload { pub conversation_id: String, pub title: String, pub needs_refinement: bool }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ConversationWorkspaceCreatedPayload {
    pub conversation_id: String,
    pub workspace_root: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)] #[serde(tag = "event", content = "payload")]
pub enum RunEvent {
    #[serde(rename = "run:phase")] Phase(RunPhasePayload),
    #[serde(rename = "run:reasoning")] Reasoning(RunDeltaPayload),
    #[serde(rename = "run:delta")] Delta(RunDeltaPayload),
    #[serde(rename = "run:attempt_reset")] AttemptReset(RunAttemptResetPayload),
    #[serde(rename = "run:done")] Done(RunDonePayload),
    #[serde(rename = "run:error")] Error(RunErrorPayload),
    #[serde(rename = "ask:required")] AskRequired(AskRequest),
    #[serde(rename = "ask:resolved")] AskResolved(AskResolvedPayload),
    #[serde(rename = "browser:space_updated")] BrowserSpaceUpdated(BrowserSpaceState),
    #[serde(rename = "ssh:status_updated")] SshStatusUpdated(SshHostSummary),
    #[serde(rename = "memory:remembered")] MemoryRemembered(MemoryRememberedPayload),
    #[serde(rename = "background:task_updated")] BackgroundTaskUpdated(BackgroundTaskInfo),
    #[serde(rename = "terminal:stream_chunk")] TerminalStreamChunk(TerminalStreamChunkPayload),
    #[serde(rename = "queue:updated")] QueueUpdated(MessageQueueSnapshot),
    #[serde(rename = "run:usage")] UsageUpdate(RunUsagePayload),
    #[serde(rename = "conversation:title_updated")] ConversationTitleUpdated(ConversationTitleUpdatedPayload),
    #[serde(rename = "conversation:workspace_created")] ConversationWorkspaceCreated(ConversationWorkspaceCreatedPayload),
    #[serde(rename = "group:round")] GroupRound(GroupRoundPayload),
}

impl RunEvent {
    pub fn event_name(&self) -> &'static str {
        match self {
            Self::Phase(_) => EVENT_RUN_PHASE, Self::Reasoning(_) => EVENT_RUN_REASONING,
            Self::Delta(_) => EVENT_RUN_DELTA, Self::AttemptReset(_) => EVENT_RUN_ATTEMPT_RESET,
            Self::Done(_) => EVENT_RUN_DONE, Self::Error(_) => EVENT_RUN_ERROR,
            Self::AskRequired(_) => EVENT_ASK_REQUIRED, Self::AskResolved(_) => EVENT_ASK_RESOLVED,
            Self::BrowserSpaceUpdated(_) => EVENT_BROWSER_SPACE_UPDATED, Self::SshStatusUpdated(_) => EVENT_SSH_STATUS_UPDATED,
            Self::MemoryRemembered(_) => EVENT_MEMORY_REMEMBERED,
            Self::BackgroundTaskUpdated(_) => EVENT_BACKGROUND_TASK_UPDATED,
            Self::TerminalStreamChunk(_) => EVENT_TERMINAL_STREAM_CHUNK, Self::QueueUpdated(_) => EVENT_QUEUE_UPDATED, Self::UsageUpdate(_) => EVENT_RUN_USAGE, Self::ConversationTitleUpdated(_) => EVENT_CONVERSATION_TITLE_UPDATED,
            Self::ConversationWorkspaceCreated(_) => EVENT_CONVERSATION_WORKSPACE_CREATED, Self::GroupRound(_) => EVENT_GROUP_ROUND,
        }
    }
    pub fn payload_json(&self) -> AppResult<Value> {
        Ok(match self {
            Self::Phase(p) => serde_json::to_value(p)?, Self::Reasoning(p) | Self::Delta(p) => serde_json::to_value(p)?,
            Self::AttemptReset(p) => serde_json::to_value(p)?, Self::Done(p) => serde_json::to_value(p)?,
            Self::Error(p) => serde_json::to_value(p)?, Self::AskRequired(p) => serde_json::to_value(p)?,
            Self::AskResolved(p) => serde_json::to_value(p)?, Self::BrowserSpaceUpdated(p) => serde_json::to_value(p)?,
            Self::SshStatusUpdated(p) => serde_json::to_value(p)?, Self::MemoryRemembered(p) => serde_json::to_value(p)?,
            Self::BackgroundTaskUpdated(p) => serde_json::to_value(p)?, Self::TerminalStreamChunk(p) => serde_json::to_value(p)?, Self::QueueUpdated(p) => serde_json::to_value(p)?, Self::UsageUpdate(p) => serde_json::to_value(p)?, Self::ConversationTitleUpdated(p) => serde_json::to_value(p)?,
            Self::ConversationWorkspaceCreated(p) => serde_json::to_value(p)?, Self::GroupRound(p) => serde_json::to_value(p)?,
        })
    }
    pub fn run_id(&self) -> Option<&str> {
        match self {
            Self::Phase(p) => Some(p.run_id.as_str()), Self::Reasoning(p) | Self::Delta(p) => Some(p.run_id.as_str()),
            Self::AttemptReset(p) => Some(p.run_id.as_str()), Self::Done(p) => Some(p.run_id.as_str()), Self::Error(p) => Some(p.run_id.as_str()), Self::UsageUpdate(p) => Some(p.run_id.as_str()),
            Self::AskRequired(_) | Self::AskResolved(_) | Self::BrowserSpaceUpdated(_) | Self::SshStatusUpdated(_)
            | Self::MemoryRemembered(_) | Self::BackgroundTaskUpdated(_) | Self::TerminalStreamChunk(_) | Self::QueueUpdated(_) | Self::ConversationTitleUpdated(_)
            | Self::ConversationWorkspaceCreated(_) | Self::GroupRound(_) => None,
        }
    }
    pub fn seq(&self) -> Option<u64> {
        match self {
            Self::Phase(p) => p.seq, Self::Reasoning(p) | Self::Delta(p) => p.seq,
            Self::AttemptReset(p) => p.seq, Self::Done(p) => p.seq, Self::Error(p) => p.seq, Self::UsageUpdate(p) => p.seq,
            Self::AskRequired(_) | Self::AskResolved(_) | Self::BrowserSpaceUpdated(_) | Self::SshStatusUpdated(_)
            | Self::MemoryRemembered(_) | Self::BackgroundTaskUpdated(_) | Self::TerminalStreamChunk(_) | Self::QueueUpdated(_) | Self::ConversationTitleUpdated(_)
            | Self::ConversationWorkspaceCreated(_) | Self::GroupRound(_) => None,
        }
    }
}

/// Sink abstraction decoupling `core` and `app` from both Tauri and HTTP shells.
pub trait EventSink: Send + Sync { fn emit(&self, event: RunEvent); }
impl<F: Fn(RunEvent) + Send + Sync> EventSink for F { fn emit(&self, event: RunEvent) { (self)(event); } }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshRawOutput { pub exit_code: i32, pub stdout: String, pub stderr: String, pub duration_ms: u64 }
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GatewayReportedUsage { pub prompt_tokens: Option<u32>, pub completion_tokens: Option<u32>, pub total_tokens: Option<u32> }
impl GatewayReportedUsage {
    pub const ZERO: Self = Self { prompt_tokens: Some(0), completion_tokens: Some(0), total_tokens: Some(0) };
    pub fn accumulate(&mut self, other: Self) {
        self.prompt_tokens = self.prompt_tokens.zip(other.prompt_tokens).map(|(left, right)| left.saturating_add(right));
        self.completion_tokens = self.completion_tokens.zip(other.completion_tokens).map(|(left, right)| left.saturating_add(right));
        self.total_tokens = self.total_tokens.zip(other.total_tokens).map(|(left, right)| left.saturating_add(right));
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolCallRequest { pub id: String, pub name: String, pub arguments: String }
#[derive(Debug)]
pub struct StreamAttemptError {
    pub error: AppError,
    pub retryable: bool,
    /// Set when the gateway returned an unsuccessful HTTP status or a protocol error envelope.
    pub upstream_response_class: Option<ErrorClass>,
    pub partial_content: String,
    pub partial_reasoning: String,
}
#[derive(Debug, Clone)]
pub struct StreamAttemptOutput {
    pub content: String, pub reasoning: String, pub tool_calls: Vec<ToolCallRequest>,
    pub reported_usage: GatewayReportedUsage, pub cancelled: bool, pub output_limited: bool,
    pub responses_output: Vec<Value>,
}
pub struct ModelStreamRequest<'a> {
    pub directory_wait: std::time::Duration,
    pub config: &'a GlobalConfig,
    pub model: &'a str,
    pub instructions: &'a str,
    pub input: std::borrow::Cow<'a, [Value]>,
    pub tools: &'a [Value],
    pub reasoning_effort: ReasoningEffort,
    pub on_accepted: Option<&'a (dyn Fn() -> AppResult<()> + Send + Sync)>,
    pub on_notice: Option<&'a (dyn Fn(&'static str, &'static str) + Send + Sync)>,
}

impl<'a> ModelStreamRequest<'a> {
    pub fn auxiliary(config: &'a GlobalConfig, instructions: &'a str, prompt: &str) -> Self {
        Self {
            directory_wait: std::time::Duration::ZERO,
            config,
            model: crate::DEFAULT_MODEL_ID,
            instructions,
            input: vec![serde_json::json!({"role":"user","content":[{"type":"input_text","text":prompt}]})].into(),
            tools: &[],
            reasoning_effort: ReasoningEffort::Default,
            on_accepted: None,
            on_notice: None,
        }
    }
}

/// Unified command table shared identically by both `desktop` (Tauri) and `server` (HTTP) shells.
#[derive(Debug, Clone, Serialize, Deserialize, TS)] #[serde(tag = "cmd", content = "args", rename_all = "snake_case")]
pub enum Command {
    GetConfig, SaveConfig { config: GlobalConfig }, ListModels, SyncGatewayModels,
    TestGatewayConnection { config: GlobalConfig }, ListSkills, ListConversations { query: Option<String> },
    #[serde(rename_all = "camelCase")] CreateConversation { title: Option<String>, active_model: Option<String>, #[serde(alias = "presetId")] skill_id: Option<String> },
    #[serde(rename_all = "camelCase")] RenameConversation { conversation_id: String, title: String },
    #[serde(rename_all = "camelCase")] UpdateConversationModel { conversation_id: String, model: String },
    #[serde(rename_all = "camelCase")] UpdateConversationSkill { conversation_id: String, #[serde(alias = "presetId")] skill_id: Option<String> },
    #[serde(rename_all = "camelCase")] CompactConversation { conversation_id: String },
    #[serde(rename_all = "camelCase")] DeleteConversation { conversation_id: String },
    #[serde(rename_all = "camelCase")] GetConversationTree { conversation_id: String },
    #[serde(rename_all = "camelCase")] SwitchBranch { conversation_id: String, parent_id: String, child_id: String },
    #[serde(rename_all = "camelCase")] ForkConversation { conversation_id: String, #[serde(default)] #[ts(optional = nullable)] from_message_id: Option<String> },
    #[serde(rename_all = "camelCase")] SetMessageMuted { conversation_id: String, message_id: String, muted: bool },
    #[serde(rename_all = "camelCase")] GetTokenBudget { conversation_id: String },
    #[serde(rename_all = "camelCase")] ListCompactionSegments { conversation_id: String },
    #[serde(rename_all = "camelCase")] RestoreCompactedSegment { conversation_id: String, segment_id: String },
    #[serde(rename_all = "camelCase")] FetchStoredOutput { ref_id: String, #[serde(default)] #[ts(optional = nullable)] conversation_id: Option<String> },
    #[serde(rename_all = "camelCase")] EnhancePrompt { raw_prompt: String, #[serde(alias = "presetId")] skill_id: Option<String>, model_id: Option<String> },
    SendMessage { req: SendMessageRequest }, RetryMessageWithModel { req: RetryMessageRequest },
    #[serde(rename_all = "camelCase")] CancelRun { run_id: String },
    #[serde(rename_all = "camelCase")] ListGroupBots { conversation_id: String },
    #[serde(rename_all = "camelCase")] SaveGroupBots { conversation_id: String, bots: Vec<GroupBot> },
    SendGroupMessage { req: GroupMessageRequest }, #[serde(rename_all = "camelCase")] CancelGroupRound { round_id: String },
    ListBrowserSpaces,
    #[serde(rename_all = "camelCase")] AllocateBrowserSpace { conversation_id: Option<String>, #[serde(default)] #[ts(optional = nullable)] profile_id: Option<String> },
    #[serde(rename_all = "camelCase")] ReleaseBrowserSpace { space_id: String },
    #[serde(rename_all = "camelCase")] PickBrowserElement { space_id: String },
    ExecuteBrowserScript { req: BrowserExecRequest },
    #[serde(rename_all = "camelCase")] ResolveAsk { request_id: String, approved: bool, note: Option<String>, #[serde(default)] #[ts(optional = nullable)] decision: Option<AskDecision> },
    ListPendingAsks, ListSshConfigAliases, ListSshProfiles, SaveSshProfile { profile: SshHostConfig },
    #[serde(rename_all = "camelCase")] DeleteSshProfile { profile_id: String },
    #[serde(rename_all = "camelCase")] ConnectSshProfile { profile_id: String, read_only_mode: Option<bool> },
    #[serde(rename_all = "camelCase")] DisconnectSshProfile { profile_id: String },
    #[serde(rename_all = "camelCase")] AddSshPortForward { profile_id: String, local_port: u16, remote_port: u16 }, #[serde(rename_all = "camelCase")] CancelSshPortForward { profile_id: String, local_port: u16, remote_port: u16 },
    ExecuteSshCommand { req: SshExecRequest },
    #[serde(rename_all = "camelCase")] GetRunTrace { run_id: Option<String>, conversation_id: Option<String>, limit: Option<u32> },
    ReportClientLog { entry: ClientLogEntry },
    // Stage 5: Memory Palace, Browser Profiles/Site Permissions/Cancel & Capabilities
    ListPalaces, SavePalace { palace: PalaceConfig },
    #[serde(rename_all = "camelCase")] DeletePalace { palace_id: String },
    #[serde(rename_all = "camelCase")] MountPalaces { conversation_id: String, palace_ids: Vec<String> },
    #[serde(rename_all = "camelCase")] ListMountedPalaces { conversation_id: String },
    #[serde(rename_all = "camelCase")] ListMemories { palace_id: String, room: Option<String>, query: Option<String>, limit: Option<u32> },
    #[serde(rename_all = "camelCase")] RememberEntry { palace_id: String, room: String, content: String, conversation_id: Option<String>, message_id: Option<String>, #[serde(default)] source: MemorySource },
    #[serde(rename_all = "camelCase")] DeleteMemory { palace_id: String, entry_id: String },
    #[serde(rename_all = "camelCase")] ExportPalace { palace_id: String },
    #[serde(rename_all = "camelCase")] ImportPalace { palace_id: String, entries: Vec<MemoryEntry> },
    #[serde(rename_all = "camelCase")] RebuildPalaceIndex { palace_id: String },
    ListBrowserProfiles,
    #[serde(rename_all = "camelCase")] CancelBrowserExec { space_id: String },
    #[serde(rename_all = "camelCase")] ListSitePermissions { conversation_id: String },
    #[serde(rename_all = "camelCase")] RevokeSitePermission { conversation_id: String, origin: String },
    #[serde(rename_all = "camelCase")] ListConversationCapabilities { conversation_id: String },
    #[serde(rename_all = "camelCase")] RevokeConversationCapability { conversation_id: String, capability: CapabilityKind },
    // Stage 7: MCP Plugins (6.9), Rules/Roles (6.10), Telemetry (7.3), Diagnose (7.6)
    ListPlugins, RegisterPluginManifest { manifest: PluginManifest },
    #[serde(rename_all = "camelCase")] ApprovePluginStart { plugin_id: String },
    #[serde(rename_all = "camelCase")] EnablePluginTools { plugin_id: String },
    #[serde(rename_all = "camelCase")] DisablePlugin { plugin_id: String },
    #[serde(rename_all = "camelCase")] DeletePlugin { plugin_id: String },
    #[serde(rename_all = "camelCase")] SetPluginToolAutoApprove { plugin_id: String, tool_name: String, auto_approve: bool },
    ListGuardRules, SaveUserGuardRule { rule: UserGuardRule },
    #[serde(rename_all = "camelCase")] DeleteUserGuardRule { rule_id: String },
    SaveRuleException { exception: GuardRuleException },
    #[serde(rename_all = "camelCase")] DeleteRuleException { exception_id: String },
    ResetGuardRules, ListAgentRoles, SaveCustomRole { role: CustomRoleConfig },
    #[serde(rename_all = "camelCase")] DeleteCustomRole { role_id: String },
    RunDiagnose,
    // Goal v0.3.0: Feedback, Monitor, Skills/Tags, Schedules, Todos/Tasks, Code Metrics, Versions
    #[serde(rename_all = "camelCase")] SubmitFeedback { title: String, description: String, #[serde(default)] #[ts(optional = nullable)] error_code: Option<String>, #[serde(default)] #[ts(optional = nullable)] source_file: Option<String>, #[serde(default)] #[ts(optional = nullable)] source_line: Option<u32>, #[serde(default)] #[ts(optional = nullable)] module_path: Option<String>, #[serde(default)] #[ts(optional = nullable)] run_id: Option<String>, #[serde(default)] #[ts(optional = nullable)] conversation_id: Option<String>, #[serde(default)] tags: Vec<String> },
    #[serde(rename_all = "camelCase")] ListFeedback { #[serde(default)] #[ts(optional = nullable)] status: Option<FeedbackStatus>, #[serde(default)] #[ts(optional = nullable)] tag: Option<String>, #[serde(default)] #[ts(optional = nullable)] limit: Option<u32> },
    #[serde(rename_all = "camelCase")] UpdateFeedbackStatus { feedback_id: String, status: FeedbackStatus },
    #[serde(rename_all = "camelCase")] GetMonitorDashboard { #[serde(default)] #[ts(optional = nullable)] window_hours: Option<u32> },
    GetCodeMetrics, ListVersionMilestones, SaveSkill { skill: Skill },
    #[serde(rename_all = "camelCase")] DeleteSkill { skill_id: String },
    ExportSkills, ImportSkills { skills: Vec<Skill> },
    #[serde(rename_all = "camelCase")] UpdateConversationTags { conversation_id: String, tags: Vec<String> },
    ListScheduleJobs, SaveScheduleJob { job: ScheduleJob },
    #[serde(rename_all = "camelCase")] DeleteScheduleJob { job_id: String },
    #[serde(rename_all = "camelCase")] ToggleScheduleJob { job_id: String, enabled: bool },
    #[serde(rename_all = "camelCase")] RunScheduleJobNow { job_id: String },
    #[serde(rename_all = "camelCase")] ListScheduleRuns { #[serde(default)] #[ts(optional = nullable)] job_id: Option<String>, #[serde(default)] #[ts(optional = nullable)] limit: Option<u32> },
    #[serde(rename_all = "camelCase")] ListTodos { #[serde(default)] #[ts(optional = nullable)] include_done: Option<bool>, #[serde(default)] #[ts(optional = nullable)] tag: Option<String> },
    SaveTodo { todo: TodoItem },
    #[serde(rename_all = "camelCase")] DeleteTodo { todo_id: String },
    #[serde(rename_all = "camelCase")] ListWorkTasks { #[serde(default)] #[ts(optional = nullable)] status: Option<WorkTaskStatus>, #[serde(default)] #[ts(optional = nullable)] assigned_role: Option<String>, #[serde(default)] #[ts(optional = nullable)] tag: Option<String> },
    SaveWorkTask { task: WorkTaskItem },
    #[serde(rename_all = "camelCase")] DeleteWorkTask { task_id: String },
    // Round 3 v0.4.0: Workspace/Git/Checkpoints, Permissions, Managed Terminal, CLI Probe, Workflow & Background Tasks
    #[serde(rename_all = "camelCase")] BindWorkspace { conversation_id: String, #[serde(default)] #[ts(optional = nullable)] workspace_root: Option<String> },
    #[serde(rename_all = "camelCase")]
    CreateWorkspace {
        conversation_id: String,
        #[serde(default)] #[ts(optional = nullable)] name: Option<String>,
    },
    #[serde(rename_all = "camelCase")] RevealWorkspace { conversation_id: String },
    #[serde(rename_all = "camelCase")] GetWorkspaceStatus { conversation_id: String },
    #[serde(rename_all = "camelCase")] CreateGitWorktree { conversation_id: String, branch_name: String },
    #[serde(rename_all = "camelCase")] GetGitDiff { conversation_id: String },
    #[serde(rename_all = "camelCase")] GetStructuredDiff { conversation_id: String, #[serde(default)] #[ts(optional = nullable)] scope: Option<String>, #[serde(default)] #[ts(optional = nullable)] checkpoint_id: Option<String> },
    #[serde(rename_all = "camelCase")] CreateCheckpoint { conversation_id: String, label: String },
    #[serde(rename_all = "camelCase")] RollbackCheckpoint { conversation_id: String, checkpoint_id: String, #[serde(default)] #[ts(optional = nullable)] truncate_conversation: Option<bool> },
    #[serde(rename_all = "camelCase")] RevertCheckpointFile { conversation_id: String, checkpoint_id: String, file_path: String },
    #[serde(rename_all = "camelCase")] SetConversationPermission { conversation_id: String, mode: PermissionMode },
    ExecuteTerminalCommand { req: TerminalExecRequest },
    #[serde(rename_all = "camelCase")] CancelTerminalCommand { exec_id: String },
    #[serde(rename_all = "camelCase")] GetWorkflowState { conversation_id: String },
    SaveWorkflowPlan { state: WorkflowState },
    #[serde(rename_all = "camelCase")] ApproveWorkflowPlan { conversation_id: String },
    #[serde(rename_all = "camelCase")] AdvanceWorkflowStage { conversation_id: String, stage: WorkflowStage },
    ListBackgroundTasks,
    #[serde(rename_all = "camelCase")] CancelBackgroundTask { task_id: String },
    #[serde(rename_all = "camelCase")] ListWorkspaceHooks { conversation_id: String },
    #[serde(rename_all = "camelCase")] ApproveWorkspaceHooks { conversation_id: String, config_sha256: String },
    #[serde(rename_all = "camelCase")] GenerateCommitMessage { conversation_id: String, #[serde(default)] files: Vec<String> }, #[serde(rename_all = "camelCase")] GenerateBranchName { #[serde(default)] #[ts(optional = nullable)] conversation_id: Option<String>, user_message: String, #[serde(default)] #[ts(optional = nullable)] naming_mode: Option<String> },
    #[serde(rename_all = "camelCase")] CommitWorkspaceChanges { conversation_id: String, subject: String, #[serde(default)] body: String, files: Vec<String> }, #[serde(rename_all = "camelCase")] PushWorkspaceBranch { conversation_id: String, #[serde(default)] #[ts(optional = nullable)] remote: Option<String>, #[serde(default)] #[ts(optional = nullable)] branch: Option<String> },
    #[serde(rename_all = "camelCase")] StartPromptFanout { conversation_id: String, prompt: String, targets: Vec<String> }, #[serde(rename_all = "camelCase")] GetFanoutSession { #[serde(default)] #[ts(optional = nullable)] session_id: Option<String>, #[serde(default)] #[ts(optional = nullable)] conversation_id: Option<String> },
    #[serde(rename_all = "camelCase")] MergeFanoutBranch { session_id: String, branch_id: String }, #[serde(rename_all = "camelCase")] DiscardFanout { session_id: String },
    #[serde(rename_all = "camelCase")] ListQueuedMessages { conversation_id: String }, #[serde(rename_all = "camelCase")] EnqueueMessage { conversation_id: String, content: String, #[serde(default)] attachments: Vec<Attachment> }, #[serde(rename_all = "camelCase")] UpdateQueuedMessage { message_id: String, content: String },
    #[serde(rename_all = "camelCase")] DeleteQueuedMessage { message_id: String }, #[serde(rename_all = "camelCase")] ResumeMessageQueue { conversation_id: String }, #[serde(rename_all = "camelCase")] InjectRunMessage { conversation_id: String, #[serde(default)] #[ts(optional = nullable)] run_id: Option<String>, content: String, #[serde(default)] #[ts(optional = nullable)] queued_message_id: Option<String> },
    // Computer Use (vercel-labs/agent-desktop + Orca guardrails)
    GetComputerStatus, #[serde(rename_all = "camelCase")] ListComputerWindows { #[serde(default)] #[ts(optional = nullable)] app: Option<String> },
    SnapshotComputer { req: ComputerSnapshotRequest }, CaptureComputerScreenshot { req: ComputerScreenshotRequest },
    #[serde(rename_all = "camelCase")] ExecuteComputerAction { #[serde(default)] #[ts(optional = nullable)] conversation_id: Option<String>, req: ComputerActionRequest },
    #[serde(rename_all = "camelCase")]
    BrowseLocalDirectories { #[serde(default)] #[ts(optional = nullable)] path: Option<String> },
    PickNativeFolder,
    #[serde(rename_all = "camelCase")]
    ListWorkspaceEntries {
        conversation_id: String,
        #[serde(default)] #[ts(optional = nullable)] rel_dir: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    ReadWorkspaceFile { conversation_id: String, rel_path: String },
    #[serde(rename_all = "camelCase")]
    WriteWorkspaceFile {
        conversation_id: String,
        rel_path: String,
        content: String,
        #[serde(default)] #[ts(optional = nullable)] expected_revision: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    MutateWorkspaceEntry {
        conversation_id: String,
        op: crate::WorkspaceEntryOp,
        rel_path: String,
        #[serde(default)] #[ts(optional = nullable)] target_rel_path: Option<String>,
        #[serde(default)] #[ts(optional = nullable)] confirm_recursive: Option<bool>,
    },
    #[serde(rename_all = "camelCase")]
    InitWorkspaceGit { conversation_id: String },
}

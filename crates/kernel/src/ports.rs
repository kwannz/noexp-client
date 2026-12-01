use std::sync::Arc;
use std::time::Duration;
use async_trait::async_trait;
use serde_json::Value;
use tokio::sync::watch;

use crate::error::{AppError, AppResult};
use crate::events::{ModelStreamRequest, SshRawOutput, StreamAttemptError, StreamAttemptOutput};
use crate::trace::RunTraceEvent;
use crate::types::{
    Attachment, BrowserAction, BrowserControlState, BrowserExecResult, BrowserHandOffInfo, BrowserProfileInfo, BrowserSpaceState, BrowserSpaceStatus, CapabilityKind, CompactionSegment,
    Conversation, ConversationCapability, ConversationPalaceMount, ConversationTreeView, CustomRoleConfig, FeedbackReport, FeedbackStatus, GitCheckpoint, GlobalConfig, GuardRuleException,
    HealthCheckItem, InterruptedRunInfo, MemoryEntry, MemorySearchHit, MessageNode, MessageQueueSnapshot, MessageRole, ModelCalibration, ModelSpec, MonitorDashboardSnapshot, PalaceConfig,
    PermissionMode, PluginManifest, PluginRecord, PluginToolInfo, QueuedMessage, ReasoningEffort, RunPhase, ScheduleJob, ScheduleRunRecord, SitePermission, Skill, SshConfigAlias, SshHostConfig,
    SshHostState, SshPortForward, StoredOutput, StructuredDiff, TerminalExecRequest, TerminalExecResult, TodoItem, TokenBudget, TokenUsage, UserGuardRule, VersionMilestone, WorkTaskItem, WorkTaskStatus,
    FanoutSessionView, WorkflowState, WorkspaceStatus,
};

/// Outcome of the most recent real secret/keychain operation (read, write, or delete).
/// Reported by `diagnose` without re-reading a config flag or performing an extra keychain read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretLastOp {
    NotYetAccessed,
    Succeeded { op: String, backend: String },
    Failed { op: String, error_code: String, detail: String },
}

/// 1. Persistent storage & message tree port (`crates/store`).
pub trait Store: Send + Sync {
    fn get_config(&self) -> AppResult<GlobalConfig>;
    fn get_config_without_secret(&self) -> AppResult<GlobalConfig> { self.get_config() }
    fn last_secret_op(&self) -> SecretLastOp { SecretLastOp::NotYetAccessed }
    fn save_config(&self, config: &GlobalConfig) -> AppResult<GlobalConfig>;
    fn deduct_balance(&self, amount_usd: f64) -> AppResult<f64>;
    fn list_skills(&self) -> AppResult<Vec<Skill>>;
    fn get_skill(&self, skill_id: &str) -> AppResult<Option<Skill>>;
    fn create_conversation(&self, title: Option<String>, active_model: Option<String>, skill_id: Option<String>) -> AppResult<Conversation>;
    fn list_conversations(&self, query: Option<&str>) -> AppResult<Vec<Conversation>>;
    fn get_conversation(&self, conversation_id: &str) -> AppResult<Conversation>;
    fn update_conversation_meta(&self, conversation_id: &str, title: Option<&str>, active_model: Option<&str>, skill_id: Option<Option<&str>>, rolling_summary: Option<Option<&str>>) -> AppResult<Conversation>;
    fn rename_conversation(&self, conversation_id: &str, title: &str) -> AppResult<Conversation>;
    fn update_conversation_model(&self, conversation_id: &str, model: &str) -> AppResult<Conversation>;
    fn update_conversation_skill(&self, conversation_id: &str, skill_id: Option<&str>) -> AppResult<Conversation>;
    fn update_conversation_rolling_summary(&self, conversation_id: &str, summary: Option<&str>) -> AppResult<Conversation>;
    fn delete_conversation(&self, conversation_id: &str) -> AppResult<bool>;
    fn insert_message_node(&self, node: &MessageNode) -> AppResult<MessageNode>;
    fn update_message_content_and_usage(&self, message_id: &str, content: &str, reasoning: Option<&str>, token_usage: Option<&TokenUsage>) -> AppResult<MessageNode>;
    fn update_message_reasoning_duration(&self, message_id: &str, duration_ms: Option<u64>) -> AppResult<MessageNode>;
    fn get_message_node(&self, message_id: &str) -> AppResult<MessageNode>;
    fn get_conversation_nodes(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>>;
    fn set_active_child(&self, conversation_id: &str, parent_id: &str, child_id: &str) -> AppResult<()>;
    fn delete_message_node(&self, message_id: &str) -> AppResult<bool>;
    fn set_message_muted(&self, conversation_id: &str, message_id: &str, muted: bool) -> AppResult<MessageNode>;
    fn get_tree_view(&self, conversation_id: &str) -> AppResult<ConversationTreeView>;
    fn get_active_path(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>>;
    #[allow(clippy::too_many_arguments)]
    fn add_message_branch(&self, conversation_id: &str, parent_id: Option<String>, role: MessageRole, model: Option<String>, content: String, reasoning: Option<String>, attachments: Vec<Attachment>, token_usage: Option<TokenUsage>) -> AppResult<MessageNode>;
    fn switch_branch(&self, conversation_id: &str, parent_id: &str, child_id: &str) -> AppResult<ConversationTreeView>;
    fn fork_conversation(&self, conversation_id: &str, from_message_id: &str) -> AppResult<Conversation>;
    fn set_message_muted_and_budget(&self, conversation_id: &str, message_id: &str, muted: bool) -> AppResult<TokenBudget>;
    fn get_token_budget(&self, conversation_id: &str) -> AppResult<TokenBudget>;
    fn save_stored_output(&self, entry: &StoredOutput) -> AppResult<StoredOutput>;
    fn save_stored_output_for_conversation(&self, _conversation_id: Option<&str>, entry: &StoredOutput) -> AppResult<StoredOutput> { self.save_stored_output(entry) }
    fn get_stored_output(&self, ref_id: &str) -> AppResult<StoredOutput>;
    fn get_stored_output_for_conversation(&self, conversation_id: &str, ref_id: &str) -> AppResult<StoredOutput>;
    fn count_stored_outputs(&self) -> AppResult<usize>;
    fn count_stored_outputs_for_conversation(&self, conversation_id: &str) -> AppResult<usize>;
    fn list_ssh_profiles(&self) -> AppResult<Vec<SshHostConfig>>;
    fn get_ssh_profile(&self, profile_id: &str) -> AppResult<SshHostConfig>;
    fn save_ssh_profile(&self, profile: &SshHostConfig) -> AppResult<SshHostConfig>;
    fn delete_ssh_profile(&self, profile_id: &str) -> AppResult<bool>;
    fn list_compaction_segments(&self, _conversation_id: &str) -> AppResult<Vec<CompactionSegment>> { Ok(Vec::new()) }
    fn save_compaction_segment(&self, segment: &CompactionSegment) -> AppResult<CompactionSegment> { Ok(segment.clone()) }
    fn set_compaction_segment_restored(&self, _conversation_id: &str, segment_id: &str, _restored: bool) -> AppResult<CompactionSegment> { Err(AppError::NotFound(format!("Compaction segment not found: {segment_id}"))) }
    fn get_model_calibration(&self, _model_id: &str) -> AppResult<Option<ModelCalibration>> { Ok(None) }
    fn upsert_model_calibration(&self, calibration: &ModelCalibration) -> AppResult<ModelCalibration> { Ok(calibration.clone()) }
    fn append_run_trace(&self, _event: &RunTraceEvent) -> AppResult<()> { Ok(()) }
    fn list_run_trace(&self, _run_id: Option<&str>, _conversation_id: Option<&str>, _limit: usize) -> AppResult<Vec<RunTraceEvent>> { Ok(Vec::new()) }
    #[allow(clippy::too_many_arguments)]
    fn upsert_run_state(&self, _run_id: &str, _parent_run_id: Option<&str>, _conversation_id: &str, _assistant_message_id: &str, _model_id: &str, _phase: RunPhase) -> AppResult<()> { Ok(()) }
    fn update_run_tool_state(&self, _run_id: &str, _tool_name: &str, _status: &str) -> AppResult<()> { Ok(()) }
    fn recover_interrupted_runs(&self) -> AppResult<Vec<InterruptedRunInfo>> { Ok(Vec::new()) }
    fn count_in_progress_runs(&self) -> AppResult<usize> { Ok(0) }
    fn list_interrupted_runs(&self, _conversation_id: &str) -> AppResult<Vec<InterruptedRunInfo>> { Ok(Vec::new()) }
    fn list_palaces(&self) -> AppResult<Vec<PalaceConfig>> { Ok(Vec::new()) }
    fn get_palace(&self, palace_id: &str) -> AppResult<PalaceConfig> { Err(AppError::NotFound(format!("Palace not found: {palace_id}"))) }
    fn save_palace(&self, palace: &PalaceConfig) -> AppResult<PalaceConfig> { Ok(palace.clone()) }
    fn delete_palace(&self, _palace_id: &str) -> AppResult<bool> { Ok(false) }
    fn list_conversation_palaces(&self, _conversation_id: &str) -> AppResult<Vec<ConversationPalaceMount>> { Ok(Vec::new()) }
    fn set_conversation_palaces(&self, _conversation_id: &str, _palace_ids: &[String]) -> AppResult<Vec<ConversationPalaceMount>> { Ok(Vec::new()) }
    fn list_site_permissions(&self, _conversation_id: &str) -> AppResult<Vec<SitePermission>> { Ok(Vec::new()) }
    fn grant_site_permission(&self, conversation_id: &str, origin: &str) -> AppResult<SitePermission> { Ok(SitePermission { conversation_id: conversation_id.to_string(), origin: origin.to_string(), granted_at: String::new() }) }
    fn revoke_site_permission(&self, _conversation_id: &str, _origin: &str) -> AppResult<bool> { Ok(false) }
    fn list_conversation_capabilities(&self, _conversation_id: &str) -> AppResult<Vec<ConversationCapability>> { Ok(Vec::new()) }
    fn grant_conversation_capability(&self, conversation_id: &str, capability: CapabilityKind) -> AppResult<ConversationCapability> { Ok(ConversationCapability { conversation_id: conversation_id.to_string(), capability, granted_at: String::new() }) }
    fn revoke_conversation_capability(&self, _conversation_id: &str, _capability: CapabilityKind) -> AppResult<bool> { Ok(false) }
    fn update_conversation_browser_state(&self, conversation_id: &str, _profile_id: Option<Option<&str>>, _state: Option<BrowserControlState>, _space_id: Option<Option<&str>>) -> AppResult<Conversation> { self.get_conversation(conversation_id) }
    // Stage 7 persistence ports
    fn list_plugins(&self) -> AppResult<Vec<PluginRecord>> { Ok(Vec::new()) }
    fn get_plugin(&self, plugin_id: &str) -> AppResult<PluginRecord> { Err(AppError::NotFound(format!("Plugin not found: {plugin_id}"))) }
    fn upsert_plugin(&self, record: &PluginRecord) -> AppResult<PluginRecord> { Ok(record.clone()) }
    fn delete_plugin(&self, _plugin_id: &str) -> AppResult<bool> { Ok(false) }
    fn set_plugin_tool_auto_approve(&self, plugin_id: &str, _tool_name: &str, _auto_approve: bool) -> AppResult<PluginRecord> { self.get_plugin(plugin_id) }
    fn list_user_guard_rules(&self) -> AppResult<Vec<UserGuardRule>> { Ok(Vec::new()) }
    fn save_user_guard_rule(&self, rule: &UserGuardRule) -> AppResult<UserGuardRule> { Ok(rule.clone()) }
    fn delete_user_guard_rule(&self, _rule_id: &str) -> AppResult<bool> { Ok(false) }
    fn list_guard_rule_exceptions(&self) -> AppResult<Vec<GuardRuleException>> { Ok(Vec::new()) }
    fn save_guard_rule_exception(&self, ex: &GuardRuleException) -> AppResult<GuardRuleException> { Ok(ex.clone()) }
    fn delete_guard_rule_exception(&self, _exception_id: &str) -> AppResult<bool> { Ok(false) }
    fn reset_user_guard_rules_and_exceptions(&self) -> AppResult<()> { Ok(()) }
    fn list_custom_roles(&self) -> AppResult<Vec<CustomRoleConfig>> { Ok(Vec::new()) }
    fn save_custom_role(&self, role: &CustomRoleConfig) -> AppResult<CustomRoleConfig> { Ok(role.clone()) }
    fn delete_custom_role(&self, _role_id: &str) -> AppResult<bool> { Ok(false) }
    // Skills, feedback, monitor, schedules & tasks persistence ports
    fn save_skill(&self, skill: &Skill) -> AppResult<Skill> { Ok(skill.clone()) }
    fn delete_skill(&self, _skill_id: &str) -> AppResult<bool> { Ok(false) }
    fn increment_skill_usage(&self, _skill_id: &str) -> AppResult<()> { Ok(()) }
    fn update_conversation_tags(&self, conversation_id: &str, _tags: &[String]) -> AppResult<Conversation> { self.get_conversation(conversation_id) }
    fn save_feedback(&self, report: &FeedbackReport) -> AppResult<FeedbackReport> { Ok(report.clone()) }
    fn list_feedback(&self, _status: Option<FeedbackStatus>, _tag: Option<&str>, _limit: usize) -> AppResult<Vec<FeedbackReport>> { Ok(Vec::new()) }
    fn update_feedback_status(&self, feedback_id: &str, _status: FeedbackStatus) -> AppResult<FeedbackReport> { Err(AppError::NotFound(format!("Feedback not found: {feedback_id}"))) }
    #[allow(clippy::too_many_arguments)]
    fn record_telemetry_metric(&self, _event: &str, _error_code: Option<&str>, _source_file: Option<&str>, _source_line: Option<u32>, _module_path: Option<&str>, _duration_ms: u32, _tokens: u32) -> AppResult<()> { Ok(()) }
    fn query_monitor_dashboard(&self, _window_hours: u32) -> AppResult<MonitorDashboardSnapshot> { Ok(MonitorDashboardSnapshot { total_runs: 0, failed_runs: 0, open_feedback: 0, total_tokens: 0, avg_run_ms: 0, hotspots: Vec::new(), buckets: Vec::new(), recent_feedback: Vec::new(), generated_at: String::new() }) }
    fn list_schedule_jobs(&self) -> AppResult<Vec<ScheduleJob>> { Ok(Vec::new()) }
    fn get_schedule_job(&self, job_id: &str) -> AppResult<ScheduleJob> { Err(AppError::NotFound(format!("Schedule job not found: {job_id}"))) }
    fn save_schedule_job(&self, job: &ScheduleJob) -> AppResult<ScheduleJob> { Ok(job.clone()) }
    fn delete_schedule_job(&self, _job_id: &str) -> AppResult<bool> { Ok(false) }
    fn save_schedule_run(&self, record: &ScheduleRunRecord) -> AppResult<ScheduleRunRecord> { Ok(record.clone()) }
    fn list_schedule_runs(&self, _job_id: Option<&str>, _limit: usize) -> AppResult<Vec<ScheduleRunRecord>> { Ok(Vec::new()) }
    fn list_todos(&self, _include_done: bool, _tag: Option<&str>) -> AppResult<Vec<TodoItem>> { Ok(Vec::new()) }
    fn save_todo(&self, todo: &TodoItem) -> AppResult<TodoItem> { Ok(todo.clone()) }
    fn delete_todo(&self, _todo_id: &str) -> AppResult<bool> { Ok(false) }
    fn list_work_tasks(&self, _status: Option<WorkTaskStatus>, _assigned_role: Option<&str>, _tag: Option<&str>) -> AppResult<Vec<WorkTaskItem>> { Ok(Vec::new()) }
    fn get_work_task(&self, task_id: &str) -> AppResult<WorkTaskItem> { Err(AppError::NotFound(format!("Work task not found: {task_id}"))) }
    fn save_work_task(&self, task: &WorkTaskItem) -> AppResult<WorkTaskItem> { Ok(task.clone()) }
    fn delete_work_task(&self, _task_id: &str) -> AppResult<bool> { Ok(false) }
    fn list_version_milestones(&self) -> AppResult<Vec<VersionMilestone>> { Ok(Vec::new()) }
    fn save_version_milestone(&self, milestone: &VersionMilestone) -> AppResult<VersionMilestone> { Ok(milestone.clone()) }
    // Round 3 v0.4.0 persistence ports: Workspace, Permissions, Checkpoints, Workflow, Terminal history
    fn update_conversation_workspace(&self, conversation_id: &str, _workspace_root: Option<&str>, _worktree_path: Option<&str>, _worktree_branch: Option<&str>) -> AppResult<Conversation> { self.get_conversation(conversation_id) }
    fn update_conversation_permission(&self, conversation_id: &str, _mode: PermissionMode) -> AppResult<Conversation> { self.get_conversation(conversation_id) }
    fn update_conversation_reasoning_effort(&self, conversation_id: &str, _effort: ReasoningEffort) -> AppResult<Conversation> { self.get_conversation(conversation_id) }
    fn list_git_checkpoints(&self, _conversation_id: &str) -> AppResult<Vec<GitCheckpoint>> { Ok(Vec::new()) }
    fn save_git_checkpoint(&self, cp: &GitCheckpoint) -> AppResult<GitCheckpoint> { Ok(cp.clone()) }
    fn get_workflow_state(&self, _conversation_id: &str) -> AppResult<Option<WorkflowState>> { Ok(None) }
    fn save_workflow_state(&self, state: &WorkflowState) -> AppResult<WorkflowState> { Ok(state.clone()) }
    fn save_terminal_history(&self, _conversation_id: Option<&str>, _res: &TerminalExecResult) -> AppResult<()> { Ok(()) }
    fn list_terminal_history(&self, _conversation_id: Option<&str>, _limit: usize) -> AppResult<Vec<TerminalExecResult>> { Ok(Vec::new()) }
    fn get_hook_approval(&self, _workspace_root: &str) -> AppResult<Option<String>> { Ok(None) }
    fn save_hook_approval(&self, _workspace_root: &str, _config_sha256: &str) -> AppResult<()> { Ok(()) }
    fn save_fanout_session(&self, session: &FanoutSessionView) -> AppResult<FanoutSessionView> { Ok(session.clone()) }
    fn get_fanout_session(&self, _session_id: Option<&str>, _conversation_id: Option<&str>) -> AppResult<Option<FanoutSessionView>> { Ok(None) }
    fn recover_interrupted_fanouts(&self) -> AppResult<Vec<FanoutSessionView>> { Ok(Vec::new()) }
    fn list_message_queue(&self, conversation_id: &str) -> AppResult<MessageQueueSnapshot> { Ok(MessageQueueSnapshot { conversation_id: conversation_id.to_string(), paused: false, pause_reason: None, items: Vec::new() }) }
    fn enqueue_message(&self, _conversation_id: &str, _content: &str, _attachments: &[Attachment]) -> AppResult<QueuedMessage> { Err(AppError::Internal("message queue unsupported".to_string())) } fn update_queued_message(&self, _message_id: &str, _content: &str) -> AppResult<QueuedMessage> { Err(AppError::Internal("message queue unsupported".to_string())) }
    fn delete_queued_message(&self, _message_id: &str) -> AppResult<Option<String>> { Ok(None) } fn dequeue_next_queued_message(&self, _conversation_id: &str, _dispatched_run_id: &str) -> AppResult<Option<QueuedMessage>> { Ok(None) }
    fn set_message_queue_paused(&self, conversation_id: &str, paused: bool, reason: Option<&str>) -> AppResult<MessageQueueSnapshot> { Ok(MessageQueueSnapshot { conversation_id: conversation_id.to_string(), paused, pause_reason: reason.map(ToString::to_string), items: Vec::new() }) } fn complete_dispatched_queued_message(&self, _run_id: &str) -> AppResult<Option<String>> { Ok(None) } fn recover_orphaned_dispatched_messages(&self) -> AppResult<Vec<QueuedMessage>> { Ok(Vec::new()) }
    fn has_conversation_file_edit_grant(&self, _conversation_id: &str) -> AppResult<bool> { Ok(false) } fn grant_conversation_file_edit(&self, _conversation_id: &str) -> AppResult<()> { Ok(()) }
    fn get_skill_approval(&self, _workspace_root: &str, _skill_name: &str) -> AppResult<Option<String>> { Ok(None) } fn save_skill_approval(&self, _workspace_root: &str, _skill_name: &str, _skill_sha256: &str) -> AppResult<()> { Ok(()) }
}

/// 2. Model gateway HTTP/SSE streaming & catalog port (`crates/net`).
#[async_trait]
pub trait ModelClient: Send + Sync {
    async fn stream_turn(&self, req: ModelStreamRequest<'_>, cancel_rx: &mut watch::Receiver<bool>, on_parsed: &(dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync)) -> Result<StreamAttemptOutput, StreamAttemptError>;
    async fn sync_gateway_models(&self, config: &GlobalConfig) -> AppResult<Vec<ModelSpec>>;
    fn find_model(&self, _model_id: &str) -> Option<ModelSpec> { None }
    fn synthesize_model_spec(&self, model_id: &str) -> ModelSpec;
}

/// 3. Embedding port (`crates/net`, Section 6.6).
#[async_trait]
pub trait Embedder: Send + Sync { async fn embed(&self, texts: &[String]) -> AppResult<Vec<Vec<f32>>>; }

/// 4. Memory palace store port (`crates/store` / `crates/net`, Section 6.6).
#[async_trait]
pub trait MemoryStore: Send + Sync {
    async fn save(&self, entry: &MemoryEntry, embedding: Option<&[f32]>) -> AppResult<MemoryEntry>;
    async fn search(&self, palace_id: &str, query: &str, query_vec: Option<&[f32]>, room: Option<&str>, limit: usize) -> AppResult<Vec<MemorySearchHit>>;
    async fn list(&self, palace_id: &str, room: Option<&str>, query: Option<&str>, limit: usize) -> AppResult<Vec<MemoryEntry>>;
    async fn delete(&self, palace_id: &str, entry_id: &str) -> AppResult<bool>;
    async fn delete_auto_for_conversation(&self, _conversation_id: &str) -> AppResult<usize> { Ok(0) }
    async fn export_entries(&self, palace_id: &str) -> AppResult<Vec<MemoryEntry>> { self.list(palace_id, None, None, 10_000).await }
    async fn import_entries(&self, _palace_id: &str, _entries: &[MemoryEntry]) -> AppResult<usize> { Ok(0) }
    async fn rebuild_index(&self, _palace_id: &str) -> AppResult<usize> { Ok(0) }
}

/// 5. Browser automation driver port (`crates/drivers`, Section 6.7).
#[async_trait]
pub trait BrowserDriver: Send + Sync {
    async fn allocate_space(&self, conversation_id: Option<String>) -> Result<BrowserSpaceState, AppError>;
    async fn allocate_space_with_profile(&self, conversation_id: Option<String>, _profile_id: Option<String>) -> Result<BrowserSpaceState, AppError> { self.allocate_space(conversation_id).await }
    async fn is_available(&self) -> bool { true }
    async fn release_space(&self, space_id: &str) -> Result<bool, AppError>;
    async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, AppError>;
    async fn execute_compound_actions(&self, space_id: &str, actions: &[BrowserAction], task_done_cleanup: bool) -> Result<BrowserExecResult, AppError>;
    async fn execute_compound_actions_on_page(&self, space_id: &str, _page_label: Option<&str>, actions: &[BrowserAction], task_done_cleanup: bool, _capture_screenshot: bool) -> Result<BrowserExecResult, AppError> { self.execute_compound_actions(space_id, actions, task_done_cleanup).await }
    async fn allocate_page(&self, _space_id: &str) -> AppResult<String> { Ok("p1".to_string()) }
    async fn close_page(&self, _space_id: &str, _page_label: &str) -> AppResult<bool> { Ok(false) }
    async fn set_space_status(&self, _space_id: &str, _status: BrowserSpaceStatus) -> Result<(), AppError> { Ok(()) }
    async fn list_profiles(&self) -> AppResult<Vec<BrowserProfileInfo>> { Ok(Vec::new()) }
    async fn hand_off_space(&self, space_id: &str, reason: &str) -> AppResult<BrowserHandOffInfo> { Ok(BrowserHandOffInfo { space_id: space_id.to_string(), reason: reason.to_string(), url: String::new(), instructions: String::new() }) }
    async fn take_over_space(&self, space_id: &str) -> AppResult<BrowserSpaceState> { Err(AppError::NotFound(format!("Browser space not found: {space_id}"))) }
    async fn finish_space(&self, space_id: &str) -> AppResult<bool> { self.release_space(space_id).await }
    async fn pick_element(&self, _space_id: &str) -> AppResult<Value> { Err(AppError::Browser("Browser element picker unavailable".to_string())) }
    async fn cancel_active(&self, _space_id: &str) -> AppResult<bool> { Ok(false) }
    async fn health_check(&self) -> Result<String, AppError> { Ok("browser driver ready".to_string()) }
}

/// 6. OpenSSH command driver port (`crates/drivers`, Section 6.8).
#[async_trait]
pub trait SshDriver: Send + Sync {
    fn list_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>> { Ok(Vec::new()) }
    async fn check_state(&self, host: &SshHostConfig) -> AppResult<SshHostState>;
    async fn connect(&self, host: &SshHostConfig) -> AppResult<SshHostState>;
    async fn disconnect(&self, host: &SshHostConfig) -> AppResult<()>;
    async fn run_command(&self, host: &SshHostConfig, command: &str, timeout: Duration, cancel_rx: Option<watch::Receiver<bool>>) -> AppResult<SshRawOutput>;
    async fn forward_port(&self, _host: &SshHostConfig, _local_port: u16, _remote_port: u16) -> AppResult<SshPortForward> { Err(AppError::Ssh("Port forwarding unsupported".to_string())) }
    async fn cancel_forward(&self, _host: &SshHostConfig, _local_port: u16, _remote_port: u16) -> AppResult<bool> { Ok(false) }
}

/// 7. MCP plugin host port (`crates/drivers`, Section 6.9).
#[async_trait]
pub trait PluginHost: Send + Sync {
    async fn start_and_discover(&self, manifest: &PluginManifest) -> AppResult<Vec<PluginToolInfo>>;
    async fn stop_plugin(&self, plugin_id: &str) -> AppResult<()>;
    async fn call_tool(&self, plugin_id: &str, tool_name: &str, args: Value) -> AppResult<Value>;
    async fn call_tool_with_options(&self, manifest: &PluginManifest, tool_name: &str, args: Value, _timeout: Option<Duration>, _cancel_rx: Option<watch::Receiver<bool>>) -> AppResult<Value> { self.call_tool(&manifest.id, tool_name, args).await }
    async fn is_running(&self, _plugin_id: &str) -> bool { false }
    async fn health_check_plugins(&self, _enabled_ids: &[String]) -> AppResult<Vec<HealthCheckItem>> { Ok(Vec::new()) }
}

/// 8. Structured log sink port (`crates/app`, `crates/net`, Section 7.3).
pub trait LogSink: Send + Sync { fn write_record(&self, level: &str, module: &str, message: &str); }

/// 9. Subsystem health probe port (implemented per crate, wired in Section 7.6).
#[async_trait]
pub trait HealthProbe: Send + Sync { fn name(&self) -> &'static str; async fn check(&self) -> AppResult<String>; }

/// Availability of the host OS terminal sandbox (R1) and OS sandbox policy computed from RunCtx.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxAvailability { Available, Unavailable { reason: String } }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSandboxPolicy {
    pub workspace_root: Option<std::path::PathBuf>, pub data_dir: Option<std::path::PathBuf>,
    pub read_only: bool, pub allow_network: bool, pub allow_unsandboxed_once: bool, pub hook_active: bool,
}
impl TerminalSandboxPolicy {
    pub fn for_workspace(workspace_root: Option<std::path::PathBuf>, data_dir: Option<std::path::PathBuf>, read_only: bool) -> Self { Self { workspace_root, data_dir, read_only, allow_network: true, allow_unsandboxed_once: false, hook_active: false } }
}
/// Explicit outcome of merging a sub-run Git worktree branch back into the parent workspace (R2).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)] #[serde(tag = "status", rename_all = "snake_case")] pub enum WorktreeMergeOutcome { Merged, Conflict { files: Vec<String> }, Failed { reason: String } }

/// 10. Local project workspace, Git worktree/diff/checkpoint, managed terminal & external CLI port (`crates/drivers`, v0.4.0).
#[async_trait]
pub trait WorkspaceHost: Send + Sync {
    async fn inspect_workspace(&self, root_path: &str, worktree_path: Option<&str>) -> AppResult<WorkspaceStatus>;
    async fn create_worktree(&self, root_path: &str, branch_name: &str) -> AppResult<(String, String)>;
    async fn create_worktree_in(&self, root_path: &str, branch_name: &str, _parent_dir: Option<&str>, _base_ref: Option<&str>) -> AppResult<(String, String)> { self.create_worktree(root_path, branch_name).await }
    async fn remove_worktree(&self, _root_path: &str, _worktree_path: &str, _branch_name: Option<&str>) -> AppResult<()> { Ok(()) }
    async fn merge_worktree_branch(&self, _root_path: &str, _branch_name: &str) -> AppResult<WorktreeMergeOutcome> { Ok(WorktreeMergeOutcome::Failed { reason: "worktree merge unsupported".to_string() }) }
    async fn git_diff(&self, cwd: &str) -> AppResult<String>;
    async fn structured_diff(&self, _cwd: &str, _from_ref: Option<&str>, _to_ref: Option<&str>, _scope: &str) -> AppResult<StructuredDiff> { Err(AppError::InvalidInput("Structured diff unsupported".to_string())) }
    async fn git_diff_range(&self, cwd: &str, _base_ref: &str, _head_ref: Option<&str>) -> AppResult<(String, Vec<String>)> { Ok((self.git_diff(cwd).await?, Vec::new())) }
    async fn list_worktrees_and_branches(&self, _root_path: &str, _branch_prefix: &str) -> AppResult<(Vec<String>, Vec<String>)> { Ok((Vec::new(), Vec::new())) }
    async fn create_checkpoint(&self, conversation_id: &str, cwd: &str, label: &str) -> AppResult<GitCheckpoint>;
    async fn create_turn_checkpoint(&self, conversation_id: &str, cwd: &str, _turn_idx: u32, label: &str) -> AppResult<GitCheckpoint> { self.create_checkpoint(conversation_id, cwd, label).await }
    async fn rollback_checkpoint(&self, cwd: &str, snapshot_ref: &str) -> AppResult<String>;
    async fn revert_file_to_checkpoint(&self, _cwd: &str, _snapshot_ref: &str, _file_path: &str) -> AppResult<String> { Err(AppError::InvalidInput("Single-file revert unsupported".to_string())) }
    async fn delete_conversation_checkpoints(&self, _cwd: &str, _conversation_id: &str) -> AppResult<u32> { Ok(0) }
    async fn migrate_legacy_checkpoints(&self, _cwd: &str, _checkpoints: &[GitCheckpoint]) -> AppResult<u32> { Ok(0) }
    async fn git_commit(&self, _cwd: &str, _message: &str, _files: &[String]) -> AppResult<String> { Err(AppError::InvalidInput("Git commit unsupported".to_string())) }
    async fn git_push(&self, _cwd: &str, _remote: Option<&str>, _branch: Option<&str>) -> AppResult<String> { Err(AppError::InvalidInput("Git push unsupported".to_string())) }
    async fn exec_terminal(&self, req: &TerminalExecRequest, on_chunk: Option<Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>>) -> AppResult<TerminalExecResult>;
    fn sandbox_availability(&self) -> SandboxAvailability;
    async fn exec_terminal_with_policy(&self, req: &TerminalExecRequest, _policy: &TerminalSandboxPolicy, on_chunk: Option<Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>>) -> AppResult<TerminalExecResult> { self.exec_terminal(req, on_chunk).await }
    async fn cancel_terminal(&self, exec_id: &str) -> AppResult<bool>;
}

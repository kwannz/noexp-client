/**
 * 职责：Rust `kernel`/`core`/`store`/`app` 自动生成的单一 TypeScript IPC/HTTP 契约类型与命令参数/返回值映射表。
 * 边界与依赖：由 `scripts/gen-bindings.mjs` 自动生成，零外部依赖，请勿手工编辑。
 * 核心不变量/约束：所有 64 位整数（`u64`/`usize`）统一映射为 `number`，桌面与 Web 壳层共享同一 `Command` 判别联合。
 */
export type AccountBetaCredit = { status: string, amount: number | null, grantedAt: string | null, };
export type AccountGroup = { id: number, name: string, };
export type AccountMonth = { start: string, end: string, timezone: string, asOf: string, requests: number, totalTokens: number, cost: number, actualCost: number, };
export type AccountPages = { register: string, purchase: string, usage: string, keys: string, connections: string, };
export type AccountSignInPayload = { loginId: string, phase: SignInPhase,
errorCode?: string | null, };
export type AccountStatus = { signedIn: boolean, loginPending: PendingSignIn | null, hasApiKey: boolean, keySource: string | null, setupNeeded: boolean, suggestedDeviceName: string | null, pages: AccountPages, };
export type AccountSummary = { balance: number, currency: string, lowBalanceThreshold: number | null, month: AccountMonth, betaCredit: AccountBetaCredit, appGroup: AccountGroup | null, email?: string | null, };
export type AgentRoleInfo = { id: string, name: string, description: string, systemPrompt: string, allowedTools: Array<string>, maxToolSteps: number, maxDurationSecs: number, isBuiltin: boolean, templateVersion?: string | null, };
export type AppErrorPayload = { code: string, class: ErrorClass, message: string, detail: string, causes: Array<string>, runId?: string | null, sourceFile?: string | null, sourceLine?: number | null, modulePath?: string | null, };
export type AskDecision = { "decision": "approve_once" } | { "decision": "approve_for_run" } | { "decision": "approve_for_conversation" } | { "decision": "allow_session_prefix", prefix: string, } | { "decision": "deny", note?: string | null, };
export type AskKind = "guard_action" | "site_access" | "enable_capability" | "trust_host";
export type AskRequest = { requestId: string, conversationId: string, spaceId: string | null, kind: AskKind, category: RiskCategory, summary: string, whyAsked: string, ruleId?: string | null, ruleLayer?: RuleLayer | null, matchedSnippet?: string | null, mergedItems: Array<string>, targetUrl: string | null, actionsPreview: Array<string>, createdAt: string, };
export type AskResolvedPayload = { requestId: string, approved: boolean, note: string | null, };
export type Attachment = { id: string, kind: string, name: string, mimeType: string, dataUrlOrPath: string, sizeBytes: number, };
export type BackgroundTaskInfo = { taskId: string, kind: BackgroundTaskKind, title: string, status: BackgroundTaskStatus, conversationId?: string | null, runId?: string | null, progressPct?: number | null, stage?: string | null, logSummary: string, startedAt: string, updatedAt: string, cancellable: boolean, };
export type BackgroundTaskKind = "agent_run" | "sub_agent" | "schedule" | "terminal" | "ssh" | "plugin" | "workflow";
export type BackgroundTaskStatus = "queued" | "running" | "awaiting_approval" | "completed" | "cancelled" | "failed" | "may_still_be_running";
export type BrowseLocalDirsResult = { currentPath: string, parentPath?: string | null, directories: Array<LocalDirEntry>, recentFolders: Array<string>, };
export type BrowserAction = { "type": "navigate", url: string, } | { "type": "wait", selector?: string | null, ms?: number | null, } | { "type": "fill", selector: string, value: string, } | { "type": "click", selector: string, } | { "type": "snapshot", max_chars?: number | null, } | { "type": "screenshot" };
export type BrowserControlState = "idle" | "agent" | "handed_off" | "user";
export type BrowserExecRequest = { conversationId: string | null, spaceId: string, actions: Array<BrowserAction>, taskDoneCleanup: boolean, };
export type BrowserExecResult = { spaceId: string, url: string, title: string, semanticSnapshot: string, screenshotBase64: string | null, cleanedUp: boolean, stepLogs: Array<string>, };
export type BrowserHandOffInfo = { spaceId: string, reason: string, url: string, instructions: string, };
export type BrowserProfileInfo = { id: string, name: string, isDefault: boolean, };
export type BrowserSpaceState = { spaceId: string, conversationId: string | null, url: string, title: string, status: BrowserSpaceStatus, lastSnapshotSummary: string | null, screenshotBase64: string | null, notice?: string | null, updatedAt: string, };
export type BrowserSpaceStatus = "idle" | "busy" | "awaiting_approval" | "closed";
export type CallbackCopy = { titleOk: string, bodyOk: string, titleFail: string, bodyFail: string, titleDeclined: string, bodyDeclined: string, };
export type CapabilityKind = "browser" | "ssh" | "computer";
export type ClearRunQueueResult = { conversationId: string, restoredMessages: Array<string>, removedCount: number, };
export type ClientLogEntry = { level: string, module: string, event: string, message: string, runId?: string | null, errorCode?: string | null, detail?: string | null, };
export type Command = { "cmd": "get_config" } | { "cmd": "save_config", "args": { config: GlobalConfig, } } | { "cmd": "list_models" } | { "cmd": "sync_gateway_models" } | { "cmd": "test_gateway_connection", "args": { config: GlobalConfig, providerId?: string | null, } } | { "cmd": "list_skills" } | { "cmd": "list_system_skills" } | { "cmd": "get_system_skill_content", "args": { skillId: string, } } | { "cmd": "update_system_skill_state", "args": { op: SystemSkillPrefOp, } } | { "cmd": "list_conversations", "args": { query: string | null, } } | { "cmd": "create_conversation", "args": { title: string | null, activeModel: string | null, skillId: string | null, workspaceRoot?: string | null, } } | { "cmd": "rename_conversation", "args": { conversationId: string, title: string, } } | { "cmd": "update_conversation_model", "args": { conversationId: string, model: string, } } | { "cmd": "update_conversation_skill", "args": { conversationId: string, skillId: string | null, } } | { "cmd": "compact_conversation", "args": { conversationId: string,
instructions?: string | null, } } | { "cmd": "cancel_compaction", "args": { conversationId: string, } } | { "cmd": "delete_conversation", "args": { conversationId: string, } } | { "cmd": "delete_message_node", "args": { conversationId: string, messageId: string, } } | { "cmd": "get_conversation_tree", "args": { conversationId: string, } } | { "cmd": "save_conversation_draft", "args": { conversationId: string, text: string, expectedRevision: number, } } | { "cmd": "switch_branch", "args": { conversationId: string, parentId: string, childId: string, } } | { "cmd": "fork_conversation", "args": { conversationId: string, fromMessageId?: string | null, } } | { "cmd": "set_message_muted", "args": { conversationId: string, messageId: string, muted: boolean, } } | { "cmd": "get_token_budget", "args": { conversationId: string, } } | { "cmd": "list_compaction_segments", "args": { conversationId: string, } } | { "cmd": "restore_compacted_segment", "args": { conversationId: string, segmentId: string, } } | { "cmd": "fetch_stored_output", "args": { refId: string, conversationId?: string | null, } } | { "cmd": "enhance_prompt", "args": { rawPrompt: string, skillId: string | null, modelId: string | null, } } | { "cmd": "send_message", "args": { req: SendMessageRequest, } } | { "cmd": "retry_message_with_model", "args": { req: RetryMessageRequest, } } | { "cmd": "cancel_run", "args": { runId: string, } } | { "cmd": "list_group_bots", "args": { conversationId: string, } } | { "cmd": "save_group_bots", "args": { conversationId: string, bots: Array<GroupBot>, } } | { "cmd": "send_group_message", "args": { req: GroupMessageRequest, } } | { "cmd": "cancel_group_round", "args": { roundId: string, } } | { "cmd": "list_browser_spaces" } | { "cmd": "allocate_browser_space", "args": { conversationId: string | null, profileId?: string | null, } } | { "cmd": "release_browser_space", "args": { spaceId: string, } } | { "cmd": "pick_browser_element", "args": { spaceId: string, } } | { "cmd": "execute_browser_script", "args": { req: BrowserExecRequest, } } | { "cmd": "resolve_ask", "args": { requestId: string, approved: boolean, note: string | null, decision?: AskDecision | null, } } | { "cmd": "list_pending_asks" } | { "cmd": "list_ssh_config_aliases" } | { "cmd": "list_ssh_profiles" } | { "cmd": "save_ssh_profile", "args": { profile: SshHostConfig, } } | { "cmd": "delete_ssh_profile", "args": { profileId: string, } } | { "cmd": "connect_ssh_profile", "args": { profileId: string, readOnlyMode: boolean | null, } } | { "cmd": "disconnect_ssh_profile", "args": { profileId: string, } } | { "cmd": "add_ssh_port_forward", "args": { profileId: string, localPort: number, remotePort: number, } } | { "cmd": "cancel_ssh_port_forward", "args": { profileId: string, localPort: number, remotePort: number, } } | { "cmd": "execute_ssh_command", "args": { req: SshExecRequest, } } | { "cmd": "bind_conversation_ssh", "args": { conversationId: string, profileId: string | null, } } | { "cmd": "set_ssh_remote_dir", "args": { profileId: string, remoteDir: string | null, } } | { "cmd": "list_ssh_remote_dir", "args": { profileId: string, path: string | null, } } | { "cmd": "read_ssh_remote_file", "args": { profileId: string, path: string, } } | { "cmd": "get_run_trace", "args": { runId: string | null, conversationId: string | null, limit: number | null, } } | { "cmd": "report_client_log", "args": { entry: ClientLogEntry, } } | { "cmd": "list_palaces" } | { "cmd": "save_palace", "args": { palace: PalaceConfig, } } | { "cmd": "delete_palace", "args": { palaceId: string, } } | { "cmd": "mount_palaces", "args": { conversationId: string, palaceIds: Array<string>, } } | { "cmd": "list_mounted_palaces", "args": { conversationId: string, } } | { "cmd": "list_memories", "args": { palaceId: string, room: string | null, query: string | null, limit: number | null, } } | { "cmd": "remember_entry", "args": { palaceId: string, room: string, content: string, conversationId: string | null, messageId: string | null, source: MemorySource, } } | { "cmd": "delete_memory", "args": { palaceId: string, entryId: string, } } | { "cmd": "export_palace", "args": { palaceId: string, } } | { "cmd": "import_palace", "args": { palaceId: string, entries: Array<MemoryEntry>, } } | { "cmd": "rebuild_palace_index", "args": { palaceId: string, } } | { "cmd": "list_browser_profiles" } | { "cmd": "cancel_browser_exec", "args": { spaceId: string, } } | { "cmd": "list_site_permissions", "args": { conversationId: string, } } | { "cmd": "revoke_site_permission", "args": { conversationId: string, origin: string, } } | { "cmd": "list_conversation_capabilities", "args": { conversationId: string, } } | { "cmd": "revoke_conversation_capability", "args": { conversationId: string, capability: CapabilityKind, } } | { "cmd": "list_plugins" } | { "cmd": "register_plugin_manifest", "args": { manifest: PluginManifest, } } | { "cmd": "approve_plugin_start", "args": { pluginId: string, } } | { "cmd": "enable_plugin_tools", "args": { pluginId: string, } } | { "cmd": "disable_plugin", "args": { pluginId: string, } } | { "cmd": "delete_plugin", "args": { pluginId: string, } } | { "cmd": "set_plugin_tool_auto_approve", "args": { pluginId: string, toolName: string, autoApprove: boolean, } } | { "cmd": "list_guard_rules" } | { "cmd": "save_user_guard_rule", "args": { rule: UserGuardRule, } } | { "cmd": "delete_user_guard_rule", "args": { ruleId: string, } } | { "cmd": "save_rule_exception", "args": { exception: GuardRuleException, } } | { "cmd": "delete_rule_exception", "args": { exceptionId: string, } } | { "cmd": "reset_guard_rules" } | { "cmd": "list_agent_roles" } | { "cmd": "save_custom_role", "args": { role: CustomRoleConfig, } } | { "cmd": "delete_custom_role", "args": { roleId: string, } } | { "cmd": "run_diagnose" } | { "cmd": "list_startup_cleanup_failures" } | { "cmd": "submit_feedback", "args": { title: string, description: string, errorCode?: string | null, sourceFile?: string | null, sourceLine?: number | null, modulePath?: string | null, runId?: string | null, conversationId?: string | null, tags: Array<string>, contactEmail?: string | null, uploadToGateway?: boolean | null, } } | { "cmd": "retry_feedback_upload", "args": { feedbackId: string, contactEmail?: string | null, } } | { "cmd": "list_feedback", "args": { status?: FeedbackStatus | null, tag?: string | null, limit?: number | null, } } | { "cmd": "update_feedback_status", "args": { feedbackId: string, status: FeedbackStatus, } } | { "cmd": "delete_feedback_report", "args": { id: string, } } | { "cmd": "get_monitor_dashboard", "args": { windowHours?: number | null, } } | { "cmd": "list_version_milestones" } | { "cmd": "save_skill", "args": { skill: Skill, } } | { "cmd": "delete_skill", "args": { skillId: string, } } | { "cmd": "export_skills" } | { "cmd": "import_skills", "args": { skills: Array<Skill>, } } | { "cmd": "update_conversation_tags", "args": { conversationId: string, tags: Array<string>, } } | { "cmd": "list_schedule_jobs" } | { "cmd": "save_schedule_job", "args": { job: ScheduleJob, } } | { "cmd": "list_schedule_versions", "args": { jobId: string, } } | { "cmd": "restore_schedule_version", "args": { jobId: string, revision: number, expectedRevision: number, } } | { "cmd": "delete_schedule_job", "args": { jobId: string, } } | { "cmd": "toggle_schedule_job", "args": { jobId: string, enabled: boolean, } } | { "cmd": "run_schedule_job_now", "args": { jobId: string,
input?: string | null, } } | { "cmd": "list_schedule_runs", "args": { jobId?: string | null, limit?: number | null, } } | { "cmd": "list_todos", "args": { includeDone?: boolean | null, tag?: string | null, } } | { "cmd": "save_todo", "args": { todo: TodoItem, } } | { "cmd": "delete_todo", "args": { todoId: string, } } | { "cmd": "list_work_tasks", "args": { status?: WorkTaskStatus | null, assignedRole?: string | null, tag?: string | null, } } | { "cmd": "save_work_task", "args": { task: WorkTaskItem, } } | { "cmd": "delete_work_task", "args": { taskId: string, } } | { "cmd": "bind_workspace", "args": { conversationId: string, workspaceRoot?: string | null, } } | { "cmd": "create_workspace", "args": { conversationId: string, name?: string | null, } } | { "cmd": "reveal_workspace", "args": { conversationId: string, } } | { "cmd": "get_workspace_status", "args": { conversationId: string, } } | { "cmd": "create_git_worktree", "args": { conversationId: string, branchName: string, } } | { "cmd": "get_git_diff", "args": { conversationId: string, } } | { "cmd": "get_structured_diff", "args": { conversationId: string, scope?: string | null, checkpointId?: string | null, } } | { "cmd": "create_checkpoint", "args": { conversationId: string, label: string, } } | { "cmd": "review_hunk", "args": { conversationId: string, scope: string, checkpointId: string | null, filePath: string, hunk: DiffHunk, decision: HunkDecision, } } | { "cmd": "undo_turn", "args": { conversationId: string, } } | { "cmd": "redo_turn", "args": { conversationId: string, } } | { "cmd": "rollback_checkpoint", "args": { conversationId: string, checkpointId: string, truncateConversation?: boolean | null, } } | { "cmd": "revert_checkpoint_file", "args": { conversationId: string, checkpointId: string, filePath: string, } } | { "cmd": "set_conversation_permission", "args": { conversationId: string, mode: PermissionMode, } } | { "cmd": "execute_terminal_command", "args": { req: TerminalExecRequest, } } | { "cmd": "execute_interactive_terminal", "args": { req: TerminalExecRequest, size: TerminalSize, } } | { "cmd": "list_terminal_sessions" } | { "cmd": "write_terminal", "args": { execId: string, input: string, } } | { "cmd": "resize_terminal", "args": { execId: string, size: TerminalSize, } } | { "cmd": "detach_terminal", "args": { execId: string, } } | { "cmd": "signal_terminal", "args": { execId: string, signal: TerminalSignal, } } | { "cmd": "cancel_terminal_command", "args": { execId: string, } } | { "cmd": "get_workflow_state", "args": { conversationId: string, } } | { "cmd": "save_workflow_plan", "args": { state: WorkflowState, } } | { "cmd": "approve_workflow_plan", "args": { conversationId: string,
expectedUpdatedAt: string | null, } } | { "cmd": "run_approved_workflow", "args": { conversationId: string, expectedUpdatedAt: string, } } | { "cmd": "advance_workflow_stage", "args": { conversationId: string, stage: WorkflowStage, } } | { "cmd": "list_background_tasks" } | { "cmd": "cancel_background_task", "args": { taskId: string, } } | { "cmd": "list_workspace_hooks", "args": { conversationId: string, } } | { "cmd": "approve_workspace_hooks", "args": { conversationId: string, configSha256: string, } } | { "cmd": "generate_commit_message", "args": { conversationId: string, files: Array<string>, } } | { "cmd": "generate_branch_name", "args": { conversationId?: string | null, userMessage: string, namingMode?: string | null, } } | { "cmd": "commit_workspace_changes", "args": { conversationId: string, subject: string, body: string, files: Array<string>, } } | { "cmd": "push_workspace_branch", "args": { conversationId: string, remote?: string | null, branch?: string | null, } } | { "cmd": "start_prompt_fanout", "args": { conversationId: string, prompt: string, targets: Array<string>, } } | { "cmd": "get_fanout_session", "args": { sessionId?: string | null, conversationId?: string | null, } } | { "cmd": "merge_fanout_branch", "args": { sessionId: string, branchId: string, } } | { "cmd": "discard_fanout", "args": { sessionId: string, } } | { "cmd": "list_queued_messages", "args": { conversationId: string, } } | { "cmd": "enqueue_message", "args": { conversationId: string, content: string, attachments: Array<Attachment>, } } | { "cmd": "update_queued_message", "args": { messageId: string, content: string, } } | { "cmd": "delete_queued_message", "args": { messageId: string, } } | { "cmd": "resume_message_queue", "args": { conversationId: string, } } | { "cmd": "inject_run_message", "args": { conversationId: string, runId?: string | null, content: string, queuedMessageId?: string | null, deliveryMode?: PiQueueDeliveryMode | null, } } | { "cmd": "clear_run_queue", "args": { conversationId: string, } } | { "cmd": "list_conversation_tool_calls", "args": { conversationId: string, } } | { "cmd": "run_user_bash", "args": { conversationId: string, command: string, excludeFromContext: boolean, } } | { "cmd": "export_pi_session_html", "args": { conversationId: string, } } | { "cmd": "list_pi_skills", "args": { conversationId?: string | null, } } | { "cmd": "get_computer_status" } | { "cmd": "list_computer_windows", "args": { app?: string | null, } } | { "cmd": "snapshot_computer", "args": { req: ComputerSnapshotRequest, } } | { "cmd": "capture_computer_screenshot", "args": { req: ComputerScreenshotRequest, } } | { "cmd": "execute_computer_action", "args": { conversationId?: string | null, req: ComputerActionRequest, } } | { "cmd": "stop_computer_control" } | { "cmd": "browse_local_directories", "args": { path?: string | null, } } | { "cmd": "pick_native_folder" } | { "cmd": "check_narration_engine" } | { "cmd": "render_narration", "args": { text: string, } } | { "cmd": "check_transcription_engine" } | { "cmd": "transcribe_audio", "args": { wav: string, } } | { "cmd": "check_video_encoder" } | { "cmd": "begin_video_export", "args": { imageCount: number, totalMillis: number, } } | { "cmd": "append_video_frame", "args": { exportId: string, millis: number,
png: string, } } | { "cmd": "finish_video_export", "args": { exportId: string, } } | { "cmd": "cancel_video_export", "args": { exportId: string, } } | { "cmd": "noexp_account_status" } | { "cmd": "noexp_account_refresh" } | { "cmd": "noexp_account_setup", "args": { deviceName: string, } } | { "cmd": "noexp_sign_out", "args": { clearAppKey: boolean, } } | { "cmd": "noexp_sign_in_start", "args": { deviceName: string, callbackCopy: CallbackCopy, } } | { "cmd": "noexp_sign_in_cancel", "args": { loginId: string, } } | { "cmd": "noexp_sign_in_open", "args": { loginId: string, } } | { "cmd": "open_noexp_page", "args": { page: GatewayPage, } } | { "cmd": "list_workspace_mentions", "args": { conversationId: string, } } | { "cmd": "read_workspace_mention", "args": { conversationId: string, target: MentionTarget, } } | { "cmd": "list_workspace_entries", "args": { conversationId: string, relDir?: string | null, committed?: boolean | null, } } | { "cmd": "read_workspace_file", "args": { conversationId: string, relPath: string, committed?: boolean | null, } } | { "cmd": "write_workspace_file", "args": { conversationId: string, relPath: string, content: string, expectedRevision?: string | null, } } | { "cmd": "mutate_workspace_entry", "args": { conversationId: string, op: WorkspaceEntryOp, relPath: string, targetRelPath?: string | null, confirmRecursive?: boolean | null, } } | { "cmd": "init_workspace_git", "args": { conversationId: string, } };
export type CommandResultMap = {
  add_ssh_port_forward: SshHostSummary,
  advance_workflow_stage: WorkflowState,
  allocate_browser_space: BrowserSpaceState,
  append_video_frame: null,
  approve_plugin_start: PluginRecord,
  approve_workflow_plan: WorkflowState,
  approve_workspace_hooks: Array<WorkspaceHookSummary>,
  begin_video_export: string,
  bind_conversation_ssh: Conversation,
  bind_workspace: WorkspaceBinding,
  browse_local_directories: BrowseLocalDirsResult,
  cancel_background_task: boolean,
  cancel_browser_exec: boolean,
  cancel_compaction: boolean,
  cancel_group_round: boolean,
  cancel_run: boolean,
  cancel_ssh_port_forward: SshHostSummary,
  cancel_terminal_command: boolean,
  cancel_video_export: boolean,
  capture_computer_screenshot: ComputerScreenshotResult,
  check_narration_engine: NarrationEngine,
  check_transcription_engine: TranscriptionEngine,
  check_video_encoder: VideoEncoderInfo,
  clear_run_queue: ClearRunQueueResult,
  commit_workspace_changes: string,
  compact_conversation: ConversationTreeView,
  connect_ssh_profile: SshHostSummary,
  create_checkpoint: GitCheckpoint,
  create_conversation: Conversation,
  create_git_worktree: Conversation,
  create_workspace: WorkspaceStatus,
  delete_conversation: boolean,
  delete_custom_role: boolean,
  delete_feedback_report: boolean,
  delete_memory: boolean,
  delete_message_node: boolean,
  delete_palace: boolean,
  delete_plugin: boolean,
  delete_queued_message: boolean,
  delete_rule_exception: boolean,
  delete_schedule_job: boolean,
  delete_skill: boolean,
  delete_ssh_profile: boolean,
  delete_todo: boolean,
  delete_user_guard_rule: boolean,
  delete_work_task: boolean,
  detach_terminal: TerminalSessionInfo,
  disable_plugin: PluginRecord,
  discard_fanout: FanoutSessionView,
  disconnect_ssh_profile: SshHostSummary,
  enable_plugin_tools: PluginRecord,
  enhance_prompt: PromptEnhanceResult,
  enqueue_message: QueuedMessage,
  execute_browser_script: BrowserExecResult,
  execute_computer_action: ComputerActionResult,
  execute_interactive_terminal: TerminalExecResult,
  execute_ssh_command: SshExecResult,
  execute_terminal_command: TerminalExecResult,
  export_palace: Array<MemoryEntry>,
  export_pi_session_html: PiExportHtmlResult,
  export_skills: Array<Skill>,
  fetch_stored_output: StoredOutput,
  finish_video_export: string,
  fork_conversation: Conversation,
  generate_branch_name: string,
  generate_commit_message: CommitMessageDraft,
  get_computer_status: ComputerStatus,
  get_config: GlobalConfig,
  get_conversation_tree: ConversationTreeView,
  get_fanout_session: FanoutSessionView | null,
  get_git_diff: string,
  get_monitor_dashboard: MonitorDashboardSnapshot,
  get_run_trace: Array<RunTraceEvent>,
  get_structured_diff: StructuredDiff,
  get_system_skill_content: SystemSkillContent,
  get_token_budget: TokenBudget,
  get_workflow_state: WorkflowState,
  get_workspace_status: WorkspaceStatus,
  import_palace: number,
  import_skills: Array<Skill>,
  init_workspace_git: WorkspaceStatus,
  inject_run_message: unknown,
  list_agent_roles: Array<AgentRoleInfo>,
  list_background_tasks: Array<BackgroundTaskInfo>,
  list_browser_profiles: Array<BrowserProfileInfo>,
  list_browser_spaces: Array<BrowserSpaceState>,
  list_compaction_segments: Array<CompactionSegment>,
  list_computer_windows: Array<ComputerWindowInfo>,
  list_conversation_capabilities: Array<ConversationCapability>,
  list_conversation_tool_calls: Array<PersistedToolCall>,
  list_conversations: Array<Conversation>,
  list_feedback: Array<FeedbackReport>,
  list_group_bots: Array<GroupBot>,
  list_guard_rules: GuardRulesSnapshot,
  list_memories: Array<MemoryEntry>,
  list_models: Array<ModelSpec>,
  list_mounted_palaces: Array<ConversationPalaceMount>,
  list_palaces: Array<PalaceConfig>,
  list_pending_asks: Array<AskRequest>,
  list_pi_skills: Array<PiDiscoveredSkill>,
  list_plugins: Array<ListedPlugin>,
  list_queued_messages: MessageQueueSnapshot,
  list_schedule_jobs: Array<ScheduleJob>,
  list_schedule_runs: Array<ScheduleRunRecord>,
  list_schedule_versions: ScheduleVersionHistory,
  list_site_permissions: Array<SitePermission>,
  list_skills: Array<Skill>,
  list_ssh_config_aliases: Array<SshConfigAlias>,
  list_ssh_profiles: Array<SshHostSummary>,
  list_ssh_remote_dir: SshRemoteListing,
  list_startup_cleanup_failures: Array<StartupCleanupFailure>,
  list_system_skills: SystemSkillsCatalog,
  list_terminal_sessions: Array<TerminalSessionInfo>,
  list_todos: Array<TodoItem>,
  list_version_milestones: Array<VersionMilestone>,
  list_work_tasks: Array<WorkTaskItem>,
  list_workspace_entries: Array<WorkspaceFileEntry>,
  list_workspace_hooks: Array<WorkspaceHookSummary>,
  list_workspace_mentions: WorkspaceMentionIndex,
  merge_fanout_branch: FanoutSessionView,
  mount_palaces: Array<ConversationPalaceMount>,
  mutate_workspace_entry: boolean,
  noexp_account_refresh: AccountSummary,
  noexp_account_setup: null,
  noexp_account_status: AccountStatus,
  noexp_sign_in_cancel: null,
  noexp_sign_in_open: null,
  noexp_sign_in_start: SignInStarted,
  noexp_sign_out: SignOutResult,
  open_noexp_page: null,
  pick_browser_element: unknown,
  pick_native_folder: string | null,
  push_workspace_branch: string,
  read_ssh_remote_file: SshRemoteFile,
  read_workspace_file: WorkspaceFileContent,
  read_workspace_mention: WorkspaceFileContent,
  rebuild_palace_index: number,
  redo_turn: string,
  register_plugin_manifest: PluginRecord,
  release_browser_space: boolean,
  remember_entry: MemoryEntry,
  rename_conversation: Conversation,
  render_narration: string,
  report_client_log: boolean,
  reset_guard_rules: GuardRulesSnapshot,
  resize_terminal: null,
  resolve_ask: boolean,
  restore_compacted_segment: ConversationTreeView,
  restore_schedule_version: ScheduleJob,
  resume_message_queue: MessageQueueSnapshot,
  retry_feedback_upload: FeedbackReport,
  retry_message_with_model: RunStartedResponse,
  reveal_workspace: boolean,
  revert_checkpoint_file: string,
  review_hunk: string,
  revoke_conversation_capability: boolean,
  revoke_site_permission: boolean,
  rollback_checkpoint: string,
  run_approved_workflow: RunStartedResponse,
  run_diagnose: DiagnoseReport,
  run_schedule_job_now: ScheduleRunRecord,
  run_user_bash: PiUserBashResult,
  save_config: GlobalConfig,
  save_conversation_draft: StoredChatDraft,
  save_custom_role: CustomRoleConfig,
  save_group_bots: Array<GroupBot>,
  save_palace: PalaceConfig,
  save_rule_exception: GuardRuleException,
  save_schedule_job: ScheduleJob,
  save_skill: Skill,
  save_ssh_profile: SshHostSummary,
  save_todo: TodoItem,
  save_user_guard_rule: UserGuardRule,
  save_work_task: WorkTaskItem,
  save_workflow_plan: WorkflowState,
  send_group_message: GroupRoundStarted,
  send_message: RunStartedResponse,
  set_conversation_permission: Conversation,
  set_message_muted: TokenBudget,
  set_plugin_tool_auto_approve: PluginRecord,
  set_ssh_remote_dir: SshHostSummary,
  signal_terminal: null,
  snapshot_computer: ComputerSnapshotResult,
  start_prompt_fanout: FanoutSessionView,
  stop_computer_control: number,
  submit_feedback: FeedbackReport,
  switch_branch: ConversationTreeView,
  sync_gateway_models: Array<ModelSpec>,
  test_gateway_connection: Array<ModelSpec>,
  toggle_schedule_job: ScheduleJob,
  transcribe_audio: string,
  undo_turn: string,
  update_conversation_model: Conversation,
  update_conversation_skill: Conversation,
  update_conversation_tags: Conversation,
  update_feedback_status: FeedbackReport,
  update_queued_message: QueuedMessage,
  update_system_skill_state: SystemSkillsCatalog,
  write_terminal: null,
  write_workspace_file: WorkspaceFileContent,
};
export type CommitMessageDraft = { subject: string, body: string, model: string, };
export type CompactionEndPayload = { conversationId: string, runId?: string | null, reason: CompactionReason, outcome: CompactionOutcome,
savedTokens?: number | null,
willRetry: boolean, errorCode?: string | null, message?: string | null, };
export type CompactionLevel = "summary";
export type CompactionModelOverride = { modelId: string, reserve: CompactionReserve, };
export type CompactionOutcome = "compacted" | "nothing_to_compact" | "cancelled" | "failed";
export type CompactionReason = "manual" | "threshold" | "overflow";
export type CompactionReserve = { "kind": "default" } | { "kind": "percent", "value": number } | { "kind": "tokens", "value": number };
export type CompactionSegment = { id: string, conversationId: string, level: CompactionLevel, startMessageId: string, endMessageId: string, messageCount: number, originalTokens: number, compactedTokens: number, savedTokens: number, summaryText: string, restored: boolean, createdAt: string, };
export type CompactionSettings = {
enabled: boolean, reserve: CompactionReserve, keepRecentTokens: number, modelOverrides: Array<CompactionModelOverride>, };
export type CompactionStartPayload = { conversationId: string, runId?: string | null, reason: CompactionReason,
willRetry: boolean, };
export type ComputerAction = { "type": "click", targetRef: string, } | { "type": "type", targetRef: string, text: string, } | { "type": "set_value", targetRef: string, value: string, } | { "type": "clear", targetRef: string, } | { "type": "focus", targetRef: string, } | { "type": "select", targetRef: string, value: string, } | { "type": "toggle", targetRef: string, } | { "type": "check", targetRef: string, } | { "type": "uncheck", targetRef: string, } | { "type": "expand", targetRef: string, } | { "type": "collapse", targetRef: string, } | { "type": "scroll_to", targetRef: string, } | { "type": "scroll", targetRef: string, direction: string, amount?: number | null, } | { "type": "right_click", targetRef: string, } | { "type": "double_click", targetRef: string, } | { "type": "triple_click", targetRef: string, } | { "type": "hover", targetRef: string, } | { "type": "press_key", combo: string, app?: string | null, windowId?: string | null, } | { "type": "mouse_click", x: number, y: number, button?: string | null, count?: number | null, } | { "type": "focus_window", app?: string | null, windowId?: string | null, title?: string | null, } | { "type": "launch_app", app: string, activate: boolean, } | { "type": "close_app", app: string, force: boolean, };
export type ComputerActionRequest = { action: ComputerAction, app?: string | null, windowId?: string | null, windowTitle?: string | null, targetLabel?: string | null, headed: boolean, verifyEffect: boolean, timeoutMs?: number | null, };
export type ComputerActionResult = { ok: boolean, command: string, headed: boolean, delivery?: string | null, retry?: string | null, suspectedNoop: boolean, noopReason?: string | null, treeDiff?: ComputerTreeDiff | null, openedSurfaces: Array<string>, rawData?: Record<string, unknown> | null, errorCode?: string | null, errorMessage?: string | null, executedAt: string, };
export type ComputerBounds = { x: number, y: number, width: number, height: number, };
export type ComputerControlPayload = { runId?: string | null, conversationId: string, active: boolean, action: string, app?: string | null, };
export type ComputerPermissions = { accessibility: ComputerPermissionState, screenRecording: ComputerPermissionState, automation: ComputerPermissionState, };
export type ComputerPermissionState = "granted" | "denied" | "unknown";
export type ComputerScreenshotRequest = { app?: string | null, windowId?: string | null, windowTitle?: string | null, screen?: number | null, };
export type ComputerScreenshotResult = { app?: string | null, windowId?: string | null, mimeType: string, width?: number | null, height?: number | null, scaleFactor?: number | null, base64Png: string, capturedAt: string, };
export type ComputerSnapshotRequest = { app?: string | null, windowId?: string | null, windowTitle?: string | null, surface?: string | null, rootRef?: string | null, interactiveOnly: boolean, compact: boolean, skeleton: boolean, maxDepth?: number | null, includeBounds: boolean, diffFromLast: boolean, timeoutMs?: number | null, };
export type ComputerSnapshotResult = { snapshotId: string, app: string, windowId?: string | null, surface: string, complete: boolean, refCount: number, tree?: Record<string, unknown> | null, diff?: ComputerTreeDiff | null, capturedAt: string, };
export type ComputerStatus = { available: boolean, binaryPath?: string | null, version?: string | null, platform?: string | null, permissions: ComputerPermissions, supportedSurfaces: Array<string>, detail?: string | null, };
export type ComputerTreeDiff = { baselineSnapshotId: string, currentSnapshotId: string, changed: boolean, addedCount: number, removedCount: number, modifiedCount: number, unchangedCount: number, truncated: boolean, summary: string, changes: Array<ComputerTreeDiffEntry>, };
export type ComputerTreeDiffEntry = { kind: ComputerTreeDiffKind, path: string, role: string, name?: string | null, refId?: string | null, oldValue?: string | null, newValue?: string | null, };
export type ComputerTreeDiffKind = "added" | "removed" | "modified";
export type ComputerWindowInfo = { id: string, appName: string, title: string, pid: number, visible: boolean, isFocused: boolean, accessible: boolean, bounds?: ComputerBounds | null, };
export type Conversation = { id: string, title: string, activeModel: string, skillId: string | null, rootMessageId: string | null, parentConversationId?: string | null, forkMessageId?: string | null, contextEndMessageId?: string | null, workspaceOwnerId?: string | null, browserProfileId?: string | null, browserControlState: BrowserControlState, browserSpaceId?: string | null, tags: Array<string>, permissionMode: PermissionMode, reasoningEffort: ReasoningEffort, workspaceRoot?: string | null, worktreePath?: string | null, worktreeBranch?: string | null,
sshProfileId?: string | null,
groupBotCount: number, createdAt: string, updatedAt: string, };
export type ConversationCapability = { conversationId: string, capability: CapabilityKind, grantedAt: string, };
export type ConversationPalaceMount = { conversationId: string, palaceId: string, mountedAt: string, };
export type ConversationTitleUpdatedPayload = { conversationId: string, title: string, needsRefinement: boolean, };
export type ConversationTreeView = { draft: StoredChatDraft, conversation: Conversation, nodes: Record<string, MessageNode>, activePath: Array<MessageNode>, budget: TokenBudget, interruptedRuns: Array<InterruptedRunInfo>, };
export type ConversationWorkspaceCreatedPayload = { conversationId: string, workspaceRoot: string, };
export type CustomRoleConfig = { id: string, name: string, description: string, systemPrompt: string, allowedTools: Array<string>, maxToolSteps: number, maxDurationSecs: number, updatedAt: string, };
export type DiagnoseReport = { checkedAt: string, overall: HealthCheckStatus, items: Array<HealthCheckItem>, };
export type DiffFile = { path: string, status: string, additions: number, deletions: number, hunks: Array<DiffHunk>, };
export type DiffHunk = { header: string, lines: Array<DiffLine>, };
export type DiffLine = { kind: string, oldLine?: number | null, newLine?: number | null, text: string, };
export type DirectDelegation = { roleId: string, task: string, };
export type EnabledPluginTool = { toolName: string, modelName: string, };
export type ErrorClass = "user_fixable" | "transient" | "bug";
export type ErrorHotspot = { errorCode: string, sourceFile?: string | null, sourceLine?: number | null, modulePath?: string | null, count: number, lastSeenAt: string, };
export type FanoutBranchSummary = { branchId: string, modelId: string, branchName: string, worktreePath: string, status: string, reply: string, error?: string | null, verificationStatus: string, diff: string, changedFiles: Array<string>, promptTokens?: number | null, completionTokens?: number | null, totalTokens?: number | null, durationMs: number, };
export type FanoutSessionView = { sessionId: string, conversationId: string, workspaceRoot: string, prompt: string, baseCheckpointId: string, baseSha: string, status: string, mergedBranchId?: string | null, preMergeCheckpointId?: string | null, mergeOutcome?: WorktreeMergeOutcome | null, branches: Array<FanoutBranchSummary>, createdAt: string, updatedAt: string, };
export type FeedbackReport = { id: string, title: string, description: string, errorCode?: string | null, sourceFile?: string | null, sourceLine?: number | null, modulePath?: string | null, runId?: string | null, conversationId?: string | null, tags: Array<string>, status: FeedbackStatus, platform: string, appVersion: string, diagnosticsJson: string, remoteTicketId?: string | null, remoteStatus?: string | null, remoteError?: string | null, createdAt: string, updatedAt: string, };
export type FeedbackStatus = "open" | "triaged" | "resolved";
export type GatewayPage = "register" | "purchase" | "usage" | "keys" | "connections";
export type GatewayTransport = "websocket" | "http";
export type GitCheckpoint = { id: string, conversationId: string, label: string, snapshotRef: string, filesChanged: number, createdAt: string, };
export type GlobalConfig = { gatewayBaseUrl: string, apiKey: string, hasApiKey: boolean, gatewayTransport: GatewayTransport, gatewayMigrationNotice: boolean, apiKeyHint?: string | null, keychainDegraded: boolean, globalUserRules: string, defaultModel: string, maxSelfHealRetries: number, defaultPermissionMode: PermissionMode, commandAllowPrefixes: Array<string>, commandDenyPrefixes: Array<string>, strictGrounding: boolean, auxiliaryModel?: string | null, commitModel?: string | null, defaultReasoningEffort: ReasoningEffort, commitStyle: string, compaction: CompactionSettings, providers: Array<ModelProviderConfig>,
gatewayGray: boolean, };
export type GroupBot = { id: string, name: string, modelId: string, role?: string | null, reasoningEffort: ReasoningEffort, palaceId?: string | null, };
export type GroupMessageRequest = { conversationId: string, content: string, mode: GroupMode, attachments: Array<Attachment>, };
export type GroupMode = { "mode": "mention", bots: Array<string>, } | { "mode": "round_robin" } | { "mode": "parallel" } | { "mode": "moderator", moderator: string, };
export type GroupNotice = { "kind": "memory_not_saved", botId: string, code: string, };
export type GroupRoundPayload = { roundId: string, conversationId: string, turns: Array<GroupTurn>, stop: GroupStop, notices: Array<GroupNotice>, };
export type GroupRoundStarted = { roundId: string, userMessageId: string, };
export type GroupStop = { "kind": "finished" } | { "kind": "turn_limit" } | { "kind": "cancelled" } | { "kind": "needs_user" } | { "kind": "moderator_error", message: string, };
export type GroupTurn = { botId: string, runId?: string | null, messageId?: string | null, end: GroupTurnEnd, usage?: TokenUsage | null, };
export type GroupTurnEnd = { "kind": "completed" } | { "kind": "failed", code: string, message: string, } | { "kind": "cancelled" } | { "kind": "unavailable", reason: string, };
export type GuardRuleException = { id: string, ruleId: string, scope: string, note: string, createdAt: string, };
export type GuardRulesSnapshot = { fixedRules: Array<GuardRuleSummary>, defaultRules: Array<GuardRuleSummary>, exceptions: Array<GuardRuleException>, userRules: Array<UserGuardRule>, };
export type GuardRuleSummary = { id: string, layer: RuleLayer, category: RiskCategory, description: string, editable: boolean, };
export type HealthCheckItem = { subsystem: string, status: HealthCheckStatus, message: string, errorCode?: string | null, };
export type HealthCheckStatus = "ok" | "warn" | "error";
export type HunkDecision = "accept" | "reject";
export type InterruptedRunInfo = { runId: string, conversationId: string, messageId: string, lastToolName?: string | null, hadInProgressTool: boolean, interruptedAt: string, };
export type LastRequestCache = { inputTokens: number | null, cachedTokens: number | null, cacheKey: PromptCacheKey, };
export type ListedPlugin = { enabledTools: Array<EnabledPluginTool>, manifest: PluginManifest, status: PluginStatus, tools: Array<PluginToolInfo>, lastError?: string | null, updatedAt: string, };
export type LocalDirEntry = { name: string, path: string, isGitRepo: boolean, };
export type MemoryBackendKind = "embedded_sqlite" | "qdrant";
export type MemoryEntry = { id: string, palaceId: string, room: string, content: string, source: MemorySource, conversationId?: string | null, messageId?: string | null, createdAt: string, };
export type MemoryRememberedPayload = { conversationId: string, entry: MemoryEntry, };
export type MemorySearchHit = { entry: MemoryEntry, score: number, tokens: number, };
export type MemorySource = "auto_distill" | "explicit_user" | "explicit_model" | "tool_artifact";
export type MentionTarget = { "kind": "file", path: string, } | { "kind": "folder", path: string, } | { "kind": "diff" } | { "kind": "role", id: string, } | { "kind": "skill", id: string, } | { "kind": "mcpTool", name: string, };
export type MessageNode = { id: string, conversationId: string, parentId: string | null, childrenIds: Array<string>, activeChildId: string | null, role: MessageRole, model: string | null, botId?: string | null, content: string, reasoning: string | null, reasoningDurationMs?: number | null, mutedFromContext: boolean, tokenCount: number, attachments: Array<Attachment>, tokenUsage: TokenUsage | null, createdAt: string, };
export type MessageQueueSnapshot = { conversationId: string, paused: boolean, pauseReason?: string | null, items: Array<QueuedMessage>, };
export type MessageRole = "system" | "user" | "assistant" | "tool";
export type MetricBucket = { label: string, runCount: number, errorCount: number, totalTokens: number, avgDurationMs: number, };
export type ModelKind = "chat" | "image";
export type ModelProviderConfig = { id: string, name: string, baseUrl: string, apiKind: ProviderApiKind, enabled: boolean, apiKey: string, hasApiKey: boolean, };
export type ModelSpec = { id: string, name: string, provider: string, providerId: string, contextWindow: number | null, kind: ModelKind, isEstimated: boolean, supportedEfforts: Array<ReasoningEffort>, defaultEffort: ReasoningEffort | null, unsupportedEfforts: Array<string>, };
export type MonitorDashboardSnapshot = { totalRuns: number, failedRuns: number, openFeedback: number, totalTokens: number, avgRunMs: number, hotspots: Array<ErrorHotspot>, buckets: Array<MetricBucket>, recentFeedback: Array<FeedbackReport>, generatedAt: string, };
export type NarrationEngine = { name: string, maxChars: number, };
export type PalaceConfig = { id: string, name: string, backend: MemoryBackendKind, externalUrl?: string | null, externalApiKey?: string | null, hasExternalApiKey: boolean, chunkSize: number, chunkOverlap: number, updatedAt: string, };
export type PendingSignIn = { loginId: string,
expiresAt: string, canOpenAuthorizationPage: boolean, };
export type PermissionMode = "plan" | "collaborate" | "yolo";
export type PersistedToolCall = { callId: string, messageId: string, turn: number, toolName: string, arguments: string, output?: string | null, isError: boolean, };
export type PiDiscoveredSkill = { name: string, description: string, path: string, scope: string, };
export type PiExportHtmlResult = { conversationId: string, fileName: string, savedPath: string, html: string, };
export type PiQueueDeliveryMode = "steer" | "follow_up";
export type PiUserBashResult = { execId: string, command: string, exitCode: number, stdout: string, stderr: string, durationMs: number, timedOut: boolean, excludedFromContext: boolean, messageNode: MessageNode, };
export type PluginManifest = { id: string, name: string, version: string, description: string, command: string, args: Array<string>, entryPath: string, envAllowlist: Array<string>, manifestHash: string, entryHash: string, };
export type PluginRecord = { manifest: PluginManifest, status: PluginStatus, tools: Array<PluginToolInfo>, lastError?: string | null, updatedAt: string, };
export type PluginStatus = "manifest_pending" | "tools_pending" | "enabled" | "disabled" | "tampered";
export type PluginToolInfo = { pluginId: string, name: string, description: string, inputSchema: Record<string, unknown>, autoApprove: boolean, };
export type PromptCacheKey = "not_sent" | "sent" | "rejected";
export type PromptEnhanceResult = { enhancedPrompt: string, model: string, };
export type ProviderApiKind = "openai_completions" | "openai_responses";
export type QueuedMessage = { id: string, conversationId: string, content: string, attachments: Array<Attachment>, status: QueuedMessageStatus, dispatchedRunId?: string | null, createdAt: string, updatedAt: string, };
export type QueuedMessageStatus = "pending" | "awaiting_confirmation" | "dispatched" | "completed" | "cancelled";
export type ReasoningEffort = "default" | "low" | "medium" | "high" | "xhigh" | "max";
export type RetryMessageRequest = { conversationId: string, targetAssistantId: string, model: string, enableThinking: boolean, enableBrowser: boolean, reasoningEffort?: ReasoningEffort | null, };
export type RiskCategory = "payment" | "send_communication" | "delete_data" | "captcha_or_2fa" | "external_submit" | "high_risk_ssh" | "computer_control";
export type RuleLayer = "fixed" | "default" | "custom";
export type RunAttemptResetPayload = { runId: string, conversationId: string, messageId: string, turn: number, attempt: number, seq?: number | null, };
export type RunDeltaPayload = { runId: string, conversationId: string, messageId: string, delta: string, seq?: number | null, };
export type RunDonePayload = { runId: string, conversationId: string, messageId: string, usage: TokenUsage | null, budget: TokenBudget, reasoningDurationMs?: number | null, groundingWarnings: Array<string>, seq?: number | null, terminal: boolean, };
export type RunErrorPayload = { runId: string, conversationId: string, messageId: string, message: string, retryAttempt: number | null, terminal: boolean, errorCode?: string | null, sourceFile?: string | null, sourceLine?: number | null, modulePath?: string | null, seq?: number | null, };
export type RunEvent = { "event": "run:phase", "payload": RunPhasePayload } | { "event": "run:reasoning", "payload": RunDeltaPayload } | { "event": "run:delta", "payload": RunDeltaPayload } | { "event": "run:attempt_reset", "payload": RunAttemptResetPayload } | { "event": "run:done", "payload": RunDonePayload } | { "event": "run:error", "payload": RunErrorPayload } | { "event": "ask:required", "payload": AskRequest } | { "event": "ask:resolved", "payload": AskResolvedPayload } | { "event": "browser:space_updated", "payload": BrowserSpaceState } | { "event": "ssh:status_updated", "payload": SshHostSummary } | { "event": "memory:remembered", "payload": MemoryRememberedPayload } | { "event": "background:task_updated", "payload": BackgroundTaskInfo } | { "event": "terminal:stream_chunk", "payload": TerminalStreamChunkPayload } | { "event": "queue:updated", "payload": MessageQueueSnapshot } | { "event": "run:usage", "payload": RunUsagePayload } | { "event": "conversation:title_updated", "payload": ConversationTitleUpdatedPayload } | { "event": "conversation:workspace_created", "payload": ConversationWorkspaceCreatedPayload } | { "event": "computer:control", "payload": ComputerControlPayload } | { "event": "group:round", "payload": GroupRoundPayload } | { "event": "compaction:start", "payload": CompactionStartPayload } | { "event": "compaction:end", "payload": CompactionEndPayload } | { "event": "account:sign_in", "payload": AccountSignInPayload } | { "event": "run:tool_execution", "payload": RunToolExecutionPayload };
export type RunPhase = "idle" | "compiling_prompt" | "streaming" | "executing_tool" | "awaiting_approval" | "self_healing" | "completed" | "cancelled" | "failed" | "interrupted";
export type RunPhasePayload = { runId: string, conversationId: string, messageId: string, phase: RunPhase, detail: string | null, seq?: number | null, terminal: boolean, };
export type RunStartedResponse = { runId: string, userMessageId?: string | null, assistantMessageId: string, };
export type RunToolExecutionPayload = { runId: string, conversationId: string, messageId: string, toolCallId: string, toolName: string, phase: ToolExecutionPhase, argumentsJson?: string | null, output?: string | null, isError: boolean, exitCode?: number | null, diff?: string | null, };
export type RunTraceEvent = { runId: string, parentRunId: string | null, conversationId: string, seq: number, ts: string, phase: string, turn: number, attempt: number, step: number, role: string | null, event: string, errorCode: string | null, summary: string, };
export type RunUsagePayload = { runId: string, conversationId: string, messageId: string, turn: number, inputTokens?: number | null, outputTokens?: number | null, contextTokens?: number | null, contextWindow?: number | null,
compactionThreshold?: number | null, conversationInputTokens?: number | null, conversationOutputTokens?: number | null, seq?: number | null, };
export type ScheduleDefinition = { name: string, prompt: string, skillId?: string | null, roleId?: string | null, model?: string | null, timeoutSecs?: number | null, trigger: ScheduleTrigger, tags: Array<string>, };
export type ScheduleJob = { id: string, name: string, prompt: string, skillId?: string | null, roleId?: string | null, conversationId?: string | null, model?: string | null, timeoutSecs?: number | null, trigger: ScheduleTrigger, enabled: boolean, tags: Array<string>, nextRunAt?: string | null, lastRunAt?: string | null, lastStatus?: string | null, runCount: number, updatedAt: string, };
export type ScheduleRunRecord = { id: string, jobId: string, runId?: string | null, status: string, summary: string, errorCode?: string | null, startedAt: string, finishedAt?: string | null, durationMs: number, };
export type ScheduleTrigger = { "kind": "interval", secs: number, } | { "kind": "cron", expr: string, } | { "kind": "once", runAt: string, };
export type ScheduleVersion = { revision: number, savedAt: string, definition: ScheduleDefinition, };
export type ScheduleVersionHistory = { limit: number, versions: Array<ScheduleVersion>, };
export type SendMessageRequest = { conversationId: string, parentId: string | null, content: string, model: string | null, skillId: string | null, attachments: Array<Attachment>, enableThinking: boolean, enableBrowser: boolean, reasoningEffort?: ReasoningEffort | null, directDelegations: Array<DirectDelegation>, preloadSkills: Array<string>, };
export type SignInPhase = "opening" | "waiting_browser" | "exchanging" | "setting_up" | "done" | "declined" | "cancelled" | "timed_out" | "failed";
export type SignInStarted = { loginId: string,
authorizeUrl: string,
opened: boolean, expiresAt: string, };
export type SignOutResult = { remoteRevoked: boolean, };
export type SitePermission = { conversationId: string, origin: string, grantedAt: string, };
export type Skill = { id: string, title: string, subtitle: string, icon: string, systemPrompt: string, enabledTools: Array<string>, defaultModel: string, category: SkillCategory, tags: Array<string>, version: string, recommendedRole?: string | null, allowedTools: Array<string>, checklist: Array<string>, usageCount: number, updatedAt: string, };
export type SkillCategory = "general" | "research" | "development" | "operations" | "analysis" | "custom";
export type SshConfigAlias = { alias: string, hostName: string | null, user: string | null, port: number | null, };
export type SshExecRequest = { conversationId: string | null, profileId: string, command: string, execId?: string | null, };
export type SshExecResult = { profileId: string, host: string, command: string, exitCode: number, stdout: string, stderr: string, storedOutputId: string | null, durationMs: number, };
export type SshHostConfig = { id: string, alias: string, label: string, readOnlyMode: boolean, updatedAt: string, remoteDir?: string | null, };
export type SshHostState = "disconnected" | "connecting" | "connected" | "direct_available" | "reconnecting" | "failed" | "stopped";
export type SshHostSummary = { id: string, alias: string, label: string, readOnlyMode: boolean, state: SshHostState, lastError: string | null, updatedAt: string, remoteDir?: string | null, forwards: Array<SshPortForward>, reconnectAttempt?: number | null, reconnectSince?: string | null, };
export type SshPortForward = { localPort: number, remotePort: number, requestedLocalPort: number, notice?: string | null, };
export type SshRemoteFile = { profileId: string, untrustedSource: string, file: WorkspaceFileContent, };
export type SshRemoteListing = { profileId: string, dir: string, entries: Array<WorkspaceFileEntry>, };
export type StartupCleanupFailure = {
path: string,
step: WorktreeCleanupStep,
detail: string,
repository: string | null,
branch: string | null,
checkedAgainAtNextStart: boolean, };
export type StoredChatDraft = { text: string, revision: number, };
export type StoredOutput = { refId: string, source: string, preview: string, content: string, totalChars: number, createdAt: string, };
export type StructuredDiff = { scope: string, isGitRepo: boolean, baseRef?: string | null, headRef?: string | null, notice?: string | null, files: Array<DiffFile>, };
export type SystemSkillContent = { id: string, slashCommand: string, markdown: string, relativeFiles: Array<string>, };
export type SystemSkillKind = "orchestrator" | "task" | "principle";
export type SystemSkillPackStatus = { "kind": "ready" } | { "kind": "unavailable", reason: string, } | { "kind": "corrupted", code: string, reason: string, };
export type SystemSkillPreferences = { packEnabled: boolean, autoRouteMandate: boolean, disabledIds: Array<string>, };
export type SystemSkillPrefOp = { "op": "set_pack_enabled", enabled: boolean, } | { "op": "set_auto_route_mandate", enabled: boolean, } | { "op": "set_skill_enabled", id: string, enabled: boolean, } | { "op": "reset_defaults" };
export type SystemSkillsCatalog = { status: SystemSkillPackStatus, packId: string, version: string, license: string, preferences: SystemSkillPreferences, skills: Array<SystemSkillSummary>, };
export type SystemSkillSummary = { id: string, packId: string, name: string, description: string, kind: SystemSkillKind, category: SkillCategory, slashCommand: string, disableModelInvocation: boolean, enabled: boolean, referenceCount: number, };
export type TerminalExecRequest = { execId?: string | null, conversationId?: string | null, cwd?: string | null, command: string, timeoutSecs?: number | null, };
export type TerminalExecResult = { execId: string, cwd: string, command: string, exitCode: number, stdout: string, stderr: string, storedOutputId?: string | null, durationMs: number, };
export type TerminalSessionInfo = { execId: string, conversationId: string | null, command: string, cwd: string, size: TerminalSize, detached: boolean, };
export type TerminalSignal = "stop" | "kill";
export type TerminalSize = { rows: number, cols: number, };
export type TerminalStreamChunkPayload = { execId: string, conversationId?: string | null, stream: string, chunk: string, };
export type TodoItem = { id: string, title: string, done: boolean, priority: TodoPriority, tags: Array<string>, dueAt?: string | null, linkedTaskId?: string | null, createdAt: string, updatedAt: string, };
export type TodoPriority = "low" | "medium" | "high" | "urgent";
export type TokenBudget = { systemProtocolTokens: number, globalRulesTokens: number, skillTokens: number, historyTokens: number, mutedSavedTokens: number, compactedSavedTokens: number, activeCompactionsCount: number, summaryTokens: number, ragTokens: number, storedOutputsCount: number, totalContextTokens: number, contextWindow: number, utilizationPct: number,
reportedContextTokens?: number | null,
trailingEstimateTokens: number, windowIsEstimated: boolean,
lastRequestCache?: LastRequestCache | null,
supersededCompactionIds: Array<string>, };
export type TokenUsage = { promptTokens: number | null, completionTokens: number | null, totalTokens: number | null, costUsd: number | null,
cachedTokens: number | null,
reasoningTokens: number | null, };
export type ToolExecutionPhase = "start" | "update" | "end";
export type TranscriptionEngine = { name: string, model: string, maxSeconds: number, };
export type UserGuardRule = { id: string, name: string, target: string, pattern: string, action: UserRuleAction, enabled: boolean, updatedAt: string, };
export type UserRuleAction = "ask" | "deny";
export type VersionMilestone = { version: string, tag: string, title: string, summary: string, releasedAt: string, changes: Array<string>, };
export type VideoEncoderInfo = { name: string, codec: string, maxImages: number, maxSeconds: number, };
export type WorkflowPlanStep = { id: string, title: string, done: boolean, verifyCmd?: string | null, detail: string, files: Array<string>, commands: Array<string>, risk: string, evidence?: string | null, };
export type WorkflowStage = "plan" | "awaiting_approval" | "execute" | "dispatched" | "verify" | "completed" | "cancelled";
export type WorkflowState = { conversationId: string, stage: WorkflowStage, summary: string, steps: Array<WorkflowPlanStep>, verification: Array<string>, openQuestions: Array<string>, groundingWarnings: Array<string>, readFiles: Array<string>, verifiedCommands: Array<string>, updatedAt: string, };
export type WorkspaceBinding = { cleanupError?: AppErrorPayload | null, id: string, title: string, activeModel: string, skillId: string | null, rootMessageId: string | null, parentConversationId?: string | null, forkMessageId?: string | null, contextEndMessageId?: string | null, workspaceOwnerId?: string | null, browserProfileId?: string | null, browserControlState: BrowserControlState, browserSpaceId?: string | null, tags: Array<string>, permissionMode: PermissionMode, reasoningEffort: ReasoningEffort, workspaceRoot?: string | null, worktreePath?: string | null, worktreeBranch?: string | null,
sshProfileId?: string | null,
groupBotCount: number, createdAt: string, updatedAt: string, };
export type WorkspaceEntryOp = "create_file" | "create_dir" | "rename" | "delete";
export type WorkspaceFileContent = { relPath: string, content: string, sizeBytes: number, isBinary: boolean, truncated: boolean, revision: string | null, };
export type WorkspaceFileEntry = { name: string, relPath: string, isDir: boolean, sizeBytes: number, gitStatus?: string | null, };
export type WorkspaceHookSummary = { source: string, event: string, command: string, glob?: string | null, timeoutSecs: number, trusted: boolean, approved: boolean, configSha256?: string | null, };
export type WorkspaceMentionIndex = { targets: Array<MentionTarget>, truncated: boolean, };
export type WorkspaceStatus = { rootPath: string, worktreePath?: string | null, branch?: string | null, isGitRepo: boolean, dirtyCount: number, changedFiles: Array<string>, contextFiles: Array<string>, checkpoints: Array<GitCheckpoint>, };
export type WorkTaskItem = { id: string, parentId?: string | null, title: string, description: string, status: WorkTaskStatus, assignedRole?: string | null, tags: Array<string>, acceptanceCriteria: Array<string>, evidenceRefs: Array<string>, linkedRunId?: string | null, progressPct: number, createdAt: string, updatedAt: string, };
export type WorkTaskStatus = "todo" | "in_progress" | "review" | "done" | "blocked";
export type WorktreeCleanupStep = "scan" | "worktreeRemove" | "worktreePrune" | "branchLookup" | "branchDelete" | "directoryRemove";
export type WorktreeMergeOutcome = { "status": "merged" } | { "status": "conflict", files: Array<string>, } | { "status": "failed", reason: string, };
export type CommandArgsMap = {
  add_ssh_port_forward: { profileId: string, localPort: number, remotePort: number, };
  advance_workflow_stage: { conversationId: string, stage: WorkflowStage, };
  allocate_browser_space: { conversationId: string | null, profileId?: string | null, };
  append_video_frame: { exportId: string, millis: number, png: string, };
  approve_plugin_start: { pluginId: string, };
  approve_workflow_plan: { conversationId: string, expectedUpdatedAt: string | null, };
  approve_workspace_hooks: { conversationId: string, configSha256: string, };
  begin_video_export: { imageCount: number, totalMillis: number, };
  bind_conversation_ssh: { conversationId: string, profileId: string | null, };
  bind_workspace: { conversationId: string, workspaceRoot?: string | null, };
  browse_local_directories: { path?: string | null, };
  cancel_background_task: { taskId: string, };
  cancel_browser_exec: { spaceId: string, };
  cancel_compaction: { conversationId: string, };
  cancel_group_round: { roundId: string, };
  cancel_run: { runId: string, };
  cancel_ssh_port_forward: { profileId: string, localPort: number, remotePort: number, };
  cancel_terminal_command: { execId: string, };
  cancel_video_export: { exportId: string, };
  capture_computer_screenshot: { req: ComputerScreenshotRequest, };
  check_narration_engine: never;
  check_transcription_engine: never;
  check_video_encoder: never;
  clear_run_queue: { conversationId: string, };
  commit_workspace_changes: { conversationId: string, subject: string, body: string, files: Array<string>, };
  compact_conversation: { conversationId: string, instructions?: string | null, };
  connect_ssh_profile: { profileId: string, readOnlyMode: boolean | null, };
  create_checkpoint: { conversationId: string, label: string, };
  create_conversation: { title: string | null, activeModel: string | null, skillId: string | null, workspaceRoot?: string | null, };
  create_git_worktree: { conversationId: string, branchName: string, };
  create_workspace: { conversationId: string, name?: string | null, };
  delete_conversation: { conversationId: string, };
  delete_custom_role: { roleId: string, };
  delete_feedback_report: { id: string, };
  delete_memory: { palaceId: string, entryId: string, };
  delete_message_node: { conversationId: string, messageId: string, };
  delete_palace: { palaceId: string, };
  delete_plugin: { pluginId: string, };
  delete_queued_message: { messageId: string, };
  delete_rule_exception: { exceptionId: string, };
  delete_schedule_job: { jobId: string, };
  delete_skill: { skillId: string, };
  delete_ssh_profile: { profileId: string, };
  delete_todo: { todoId: string, };
  delete_user_guard_rule: { ruleId: string, };
  delete_work_task: { taskId: string, };
  detach_terminal: { execId: string, };
  disable_plugin: { pluginId: string, };
  discard_fanout: { sessionId: string, };
  disconnect_ssh_profile: { profileId: string, };
  enable_plugin_tools: { pluginId: string, };
  enhance_prompt: { rawPrompt: string, skillId: string | null, modelId: string | null, };
  enqueue_message: { conversationId: string, content: string, attachments: Array<Attachment>, };
  execute_browser_script: { req: BrowserExecRequest, };
  execute_computer_action: { conversationId?: string | null, req: ComputerActionRequest, };
  execute_interactive_terminal: { req: TerminalExecRequest, size: TerminalSize, };
  execute_ssh_command: { req: SshExecRequest, };
  execute_terminal_command: { req: TerminalExecRequest, };
  export_palace: { palaceId: string, };
  export_pi_session_html: { conversationId: string, };
  export_skills: never;
  fetch_stored_output: { refId: string, conversationId?: string | null, };
  finish_video_export: { exportId: string, };
  fork_conversation: { conversationId: string, fromMessageId?: string | null, };
  generate_branch_name: { conversationId?: string | null, userMessage: string, namingMode?: string | null, };
  generate_commit_message: { conversationId: string, files: Array<string>, };
  get_computer_status: never;
  get_config: never;
  get_conversation_tree: { conversationId: string, };
  get_fanout_session: { sessionId?: string | null, conversationId?: string | null, };
  get_git_diff: { conversationId: string, };
  get_monitor_dashboard: { windowHours?: number | null, };
  get_run_trace: { runId: string | null, conversationId: string | null, limit: number | null, };
  get_structured_diff: { conversationId: string, scope?: string | null, checkpointId?: string | null, };
  get_system_skill_content: { skillId: string, };
  get_token_budget: { conversationId: string, };
  get_workflow_state: { conversationId: string, };
  get_workspace_status: { conversationId: string, };
  import_palace: { palaceId: string, entries: Array<MemoryEntry>, };
  import_skills: { skills: Array<Skill>, };
  init_workspace_git: { conversationId: string, };
  inject_run_message: { conversationId: string, runId?: string | null, content: string, queuedMessageId?: string | null, deliveryMode?: PiQueueDeliveryMode | null, };
  list_agent_roles: never;
  list_background_tasks: never;
  list_browser_profiles: never;
  list_browser_spaces: never;
  list_compaction_segments: { conversationId: string, };
  list_computer_windows: { app?: string | null, };
  list_conversation_capabilities: { conversationId: string, };
  list_conversation_tool_calls: { conversationId: string, };
  list_conversations: { query: string | null, };
  list_feedback: { status?: FeedbackStatus | null, tag?: string | null, limit?: number | null, };
  list_group_bots: { conversationId: string, };
  list_guard_rules: never;
  list_memories: { palaceId: string, room: string | null, query: string | null, limit: number | null, };
  list_models: never;
  list_mounted_palaces: { conversationId: string, };
  list_palaces: never;
  list_pending_asks: never;
  list_pi_skills: { conversationId?: string | null, };
  list_plugins: never;
  list_queued_messages: { conversationId: string, };
  list_schedule_jobs: never;
  list_schedule_runs: { jobId?: string | null, limit?: number | null, };
  list_schedule_versions: { jobId: string, };
  list_site_permissions: { conversationId: string, };
  list_skills: never;
  list_ssh_config_aliases: never;
  list_ssh_profiles: never;
  list_ssh_remote_dir: { profileId: string, path: string | null, };
  list_startup_cleanup_failures: never;
  list_system_skills: never;
  list_terminal_sessions: never;
  list_todos: { includeDone?: boolean | null, tag?: string | null, };
  list_version_milestones: never;
  list_work_tasks: { status?: WorkTaskStatus | null, assignedRole?: string | null, tag?: string | null, };
  list_workspace_entries: { conversationId: string, relDir?: string | null, committed?: boolean | null, };
  list_workspace_hooks: { conversationId: string, };
  list_workspace_mentions: { conversationId: string, };
  merge_fanout_branch: { sessionId: string, branchId: string, };
  mount_palaces: { conversationId: string, palaceIds: Array<string>, };
  mutate_workspace_entry: { conversationId: string, op: WorkspaceEntryOp, relPath: string, targetRelPath?: string | null, confirmRecursive?: boolean | null, };
  noexp_account_refresh: never;
  noexp_account_setup: { deviceName: string, };
  noexp_account_status: never;
  noexp_sign_in_cancel: { loginId: string, };
  noexp_sign_in_open: { loginId: string, };
  noexp_sign_in_start: { deviceName: string, callbackCopy: CallbackCopy, };
  noexp_sign_out: { clearAppKey: boolean, };
  open_noexp_page: { page: GatewayPage, };
  pick_browser_element: { spaceId: string, };
  pick_native_folder: never;
  push_workspace_branch: { conversationId: string, remote?: string | null, branch?: string | null, };
  read_ssh_remote_file: { profileId: string, path: string, };
  read_workspace_file: { conversationId: string, relPath: string, committed?: boolean | null, };
  read_workspace_mention: { conversationId: string, target: MentionTarget, };
  rebuild_palace_index: { palaceId: string, };
  redo_turn: { conversationId: string, };
  register_plugin_manifest: { manifest: PluginManifest, };
  release_browser_space: { spaceId: string, };
  remember_entry: { palaceId: string, room: string, content: string, conversationId: string | null, messageId: string | null, source: MemorySource, };
  rename_conversation: { conversationId: string, title: string, };
  render_narration: { text: string, };
  report_client_log: { entry: ClientLogEntry, };
  reset_guard_rules: never;
  resize_terminal: { execId: string, size: TerminalSize, };
  resolve_ask: { requestId: string, approved: boolean, note: string | null, decision?: AskDecision | null, };
  restore_compacted_segment: { conversationId: string, segmentId: string, };
  restore_schedule_version: { jobId: string, revision: number, expectedRevision: number, };
  resume_message_queue: { conversationId: string, };
  retry_feedback_upload: { feedbackId: string, contactEmail?: string | null, };
  retry_message_with_model: { req: RetryMessageRequest, };
  reveal_workspace: { conversationId: string, };
  revert_checkpoint_file: { conversationId: string, checkpointId: string, filePath: string, };
  review_hunk: { conversationId: string, scope: string, checkpointId: string | null, filePath: string, hunk: DiffHunk, decision: HunkDecision, };
  revoke_conversation_capability: { conversationId: string, capability: CapabilityKind, };
  revoke_site_permission: { conversationId: string, origin: string, };
  rollback_checkpoint: { conversationId: string, checkpointId: string, truncateConversation?: boolean | null, };
  run_approved_workflow: { conversationId: string, expectedUpdatedAt: string, };
  run_diagnose: never;
  run_schedule_job_now: { jobId: string, input?: string | null, };
  run_user_bash: { conversationId: string, command: string, excludeFromContext: boolean, };
  save_config: { config: GlobalConfig, };
  save_conversation_draft: { conversationId: string, text: string, expectedRevision: number, };
  save_custom_role: { role: CustomRoleConfig, };
  save_group_bots: { conversationId: string, bots: Array<GroupBot>, };
  save_palace: { palace: PalaceConfig, };
  save_rule_exception: { exception: GuardRuleException, };
  save_schedule_job: { job: ScheduleJob, };
  save_skill: { skill: Skill, };
  save_ssh_profile: { profile: SshHostConfig, };
  save_todo: { todo: TodoItem, };
  save_user_guard_rule: { rule: UserGuardRule, };
  save_work_task: { task: WorkTaskItem, };
  save_workflow_plan: { state: WorkflowState, };
  send_group_message: { req: GroupMessageRequest, };
  send_message: { req: SendMessageRequest, };
  set_conversation_permission: { conversationId: string, mode: PermissionMode, };
  set_message_muted: { conversationId: string, messageId: string, muted: boolean, };
  set_plugin_tool_auto_approve: { pluginId: string, toolName: string, autoApprove: boolean, };
  set_ssh_remote_dir: { profileId: string, remoteDir: string | null, };
  signal_terminal: { execId: string, signal: TerminalSignal, };
  snapshot_computer: { req: ComputerSnapshotRequest, };
  start_prompt_fanout: { conversationId: string, prompt: string, targets: Array<string>, };
  stop_computer_control: never;
  submit_feedback: { title: string, description: string, errorCode?: string | null, sourceFile?: string | null, sourceLine?: number | null, modulePath?: string | null, runId?: string | null, conversationId?: string | null, tags: Array<string>, contactEmail?: string | null, uploadToGateway?: boolean | null, };
  switch_branch: { conversationId: string, parentId: string, childId: string, };
  sync_gateway_models: never;
  test_gateway_connection: { config: GlobalConfig, providerId?: string | null, };
  toggle_schedule_job: { jobId: string, enabled: boolean, };
  transcribe_audio: { wav: string, };
  undo_turn: { conversationId: string, };
  update_conversation_model: { conversationId: string, model: string, };
  update_conversation_skill: { conversationId: string, skillId: string | null, };
  update_conversation_tags: { conversationId: string, tags: Array<string>, };
  update_feedback_status: { feedbackId: string, status: FeedbackStatus, };
  update_queued_message: { messageId: string, content: string, };
  update_system_skill_state: { op: SystemSkillPrefOp, };
  write_terminal: { execId: string, input: string, };
  write_workspace_file: { conversationId: string, relPath: string, content: string, expectedRevision?: string | null, };
};

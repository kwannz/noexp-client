/**
 * 职责：统一桌面（Tauri `invoke_command`）与 Web（`POST /api/command`）双模强类型 `ipc` 客户端与事件桥接。
 * 边界与依赖：依赖 `@/core/bindings`（`CommandArgsMap` / `CommandResultMap`）、`@/core/errors`、`./httpShell` 与 `@/core/slideDrafts`。
 * 核心不变量/约束：所有命令方法参数与返回值 100% 由生成绑定推导，零 `as any` 断言，失败统一包装为 `CommandError`。
 */
import { invoke } from "@tauri-apps/api/core";
import { listen as tauriListen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Command, GlobalConfig, ModelSpec } from "@/core/bindings";
import { toCommandError } from "@/core/errors";
import { keepSlideDraftsOfMessages } from "@/core/slideDrafts";
import { createHttpShellClient, type HarnessEventName, type HarnessEventPayload } from "@/core/transport/httpShell";
import type {
  CommandArgs as A,
  CommandInvoker,
  CommandOf,
  CommandOptions,
  CommandParams as P,
  CommandResult,
} from "@/core/transport/types";

export type { HarnessEventName, HarnessEventPayload };

export interface GatewayTestResult {
  ok: boolean;
  latencyMs: number;
  modelCount: number;
  models: ModelSpec[];
  error?: unknown;
}

export interface PickedBrowserElement {
  cancelled: boolean;
  tag: string | null;
  screenshotBase64: string | null;
  untrustedQuote: string | null;
}

function readPickedBrowserElement(value: unknown): PickedBrowserElement {
  if (typeof value !== "object" || value === null || !("cancelled" in value) || typeof value.cancelled !== "boolean") {
    throw new Error("pick_browser_element answered without a valid PickedBrowserElement object");
  }
  const rec: Record<string, unknown> = value;
  const text = (field: unknown): string | null => (typeof field === "string" ? field : null);
  return {
    cancelled: value.cancelled,
    tag: text(rec.tag),
    screenshotBase64: text(rec.screenshotBase64),
    untrustedQuote: text(rec.untrustedQuote),
  };
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && ("__TAURI_INTERNALS__" in window || "__TAURI__" in window);
}

export interface ProviderCredentialState {
  enabled: boolean;
  apiKey: string;
  hasApiKey: boolean;
}

export function isGatewayConfigured(
  config: (Pick<GlobalConfig, "apiKey" | "hasApiKey"> & { providers?: readonly ProviderCredentialState[] }) | null,
): boolean {
  if (!config) return false;
  if (config.hasApiKey || config.apiKey.trim().length > 0) return true;
  return Boolean(config.providers?.some((p) => p.enabled && (p.hasApiKey || p.apiKey.trim().length > 0)));
}

export function getPreviewSandboxUrl(env?: { isTauri?: boolean; platform?: string }): string {
  if (!(env?.isTauri ?? isTauriRuntime())) return "/__preview_sandbox";
  const platform = env?.platform ?? (typeof navigator !== "undefined" ? `${navigator.platform || ""} ${navigator.userAgent || ""}` : "");
  return /win/i.test(platform) ? "http://noexp-preview.localhost/sandbox" : "noexp-preview://localhost/sandbox";
}

const httpClient = createHttpShellClient();

const callCommand: CommandInvoker = async <C extends Command["cmd"]>(
  command: CommandOf<C>,
  options?: CommandOptions,
): Promise<CommandResult<C>> => {
  try {
    return isTauriRuntime()
      ? await invoke<CommandResult<C>>("invoke_command", { payload: command })
      : await httpClient.sendCommand(command, options);
  } catch (rejection) {
    throw toCommandError(rejection);
  }
};

export function createIpc(call: CommandInvoker) {
  return {
    getConfig: () => call({ cmd: "get_config" }),
    saveConfig: (config: A<"save_config">["config"]) => call({ cmd: "save_config", args: { config } }),
    syncGatewayModels: () => call({ cmd: "sync_gateway_models" }),
    async testGatewayConnection(
      overrideConfig?: Partial<A<"test_gateway_connection">["config"]>,
      providerId?: string | null,
    ): Promise<GatewayTestResult> {
      const start = Date.now();
      try {
        const models = overrideConfig
          ? await call({
            cmd: "test_gateway_connection",
            args: {
              config: { ...(await call({ cmd: "get_config" })), ...overrideConfig },
              ...(providerId !== undefined ? { providerId } : {}),
            },
          })
          : await call({ cmd: "sync_gateway_models" });
        return { ok: true, latencyMs: Math.max(1, Date.now() - start), modelCount: models.length, models };
      } catch (error) {
        return { ok: false, latencyMs: Math.max(1, Date.now() - start), modelCount: 0, models: [], error };
      }
    },
    listSkills: () => call({ cmd: "list_skills" }),
    listSystemSkills: () => call({ cmd: "list_system_skills" }),
    getSystemSkillContent: (skillId: string) => call({ cmd: "get_system_skill_content", args: { skillId } }),
    updateSystemSkillState: (op: A<"update_system_skill_state">["op"]) => call({ cmd: "update_system_skill_state", args: { op } }),
    saveSkill: (skill: A<"save_skill">["skill"]) => call({ cmd: "save_skill", args: { skill } }),
    deleteSkill: (skillId: string) => call({ cmd: "delete_skill", args: { skillId } }),
    importSkills: (skills: A<"import_skills">["skills"]) => call({ cmd: "import_skills", args: { skills } }),
    updateConversationTags: (conversationId: string, tags: string[]) => call({ cmd: "update_conversation_tags", args: { conversationId, tags } }),
    listConversations: (query: string | null = null) => call({ cmd: "list_conversations", args: { query } }),
    createConversation: (p: Partial<Pick<A<"create_conversation">, "title" | "skillId" | "workspaceRoot">> & { model?: string | null }) =>
      call({ cmd: "create_conversation", args: { title: p.title ?? null, activeModel: p.model ?? null, skillId: p.skillId ?? null, workspaceRoot: p.workspaceRoot ?? null } }),
    async renameConversation(conversationId: string, title: string) {
      const clean = title.trim();
      return clean ? call({ cmd: "rename_conversation", args: { conversationId, title: clean } }) : null;
    },
    deleteConversation: (conversationId: string) => call({ cmd: "delete_conversation", args: { conversationId } }),
    updateConversationSkill: (args: A<"update_conversation_skill">) => call({ cmd: "update_conversation_skill", args }),
    async updateConversationModel(conversationId: string, model: string) {
      const clean = model.trim();
      return clean ? call({ cmd: "update_conversation_model", args: { conversationId, model: clean } }) : null;
    },
    compactConversation: (args: A<"compact_conversation">) => call({ cmd: "compact_conversation", args }),
    cancelCompaction: (conversationId: string) => call({ cmd: "cancel_compaction", args: { conversationId } }),
    async getConversationTree(conversationId: string) {
      const view = await call({ cmd: "get_conversation_tree", args: { conversationId } });
      keepSlideDraftsOfMessages(view.conversation.id, Object.keys(view.nodes));
      return view;
    },
    saveConversationDraft: (args: A<"save_conversation_draft">, options?: CommandOptions) => call({ cmd: "save_conversation_draft", args }, options),
    switchBranch: (args: A<"switch_branch">) => call({ cmd: "switch_branch", args }),
    forkConversation: (args: A<"fork_conversation">) => call({ cmd: "fork_conversation", args }),
    setMessageMuted: (args: A<"set_message_muted">) => call({ cmd: "set_message_muted", args }),
    deleteMessageNode: (conversationId: string, messageId: string) => call({ cmd: "delete_message_node", args: { conversationId, messageId } }),
    getTokenBudget: (conversationId: string) => call({ cmd: "get_token_budget", args: { conversationId } }),
    listCompactionSegments: (conversationId: string) => call({ cmd: "list_compaction_segments", args: { conversationId } }),
    restoreCompactedSegment: (args: A<"restore_compacted_segment">) => call({ cmd: "restore_compacted_segment", args }),
    fetchStoredOutput: (refId: string, conversationId: string | null = null) => call({ cmd: "fetch_stored_output", args: { refId, conversationId } }),
    enhancePrompt: (p: P<"enhance_prompt", "skillId" | "modelId">) =>
      call({ cmd: "enhance_prompt", args: { rawPrompt: p.rawPrompt, skillId: p.skillId ?? null, modelId: p.modelId ?? null } }),
    sendMessage: (req: A<"send_message">["req"]) => call({ cmd: "send_message", args: { req } }),
    retryMessageWithModel: (req: A<"retry_message_with_model">["req"]) => call({ cmd: "retry_message_with_model", args: { req } }),
    cancelRun: (runId: string) => call({ cmd: "cancel_run", args: { runId } }),
    listGroupBots: (conversationId: string) => call({ cmd: "list_group_bots", args: { conversationId } }),
    saveGroupBots: (conversationId: string, bots: A<"save_group_bots">["bots"]) => call({ cmd: "save_group_bots", args: { conversationId, bots } }),
    sendGroupMessage: (req: A<"send_group_message">["req"]) => call({ cmd: "send_group_message", args: { req } }),
    cancelGroupRound: (roundId: string) => call({ cmd: "cancel_group_round", args: { roundId } }),
    listQueuedMessages: (conversationId: string) => call({ cmd: "list_queued_messages", args: { conversationId } }),
    enqueueMessage: (p: P<"enqueue_message", "attachments">) =>
      call({ cmd: "enqueue_message", args: { conversationId: p.conversationId, content: p.content, attachments: p.attachments ?? [] } }),
    updateQueuedMessage: (args: A<"update_queued_message">) =>
      call({ cmd: "update_queued_message", args: { messageId: args.messageId, content: args.content } }),
    deleteQueuedMessage: (messageId: string) => call({ cmd: "delete_queued_message", args: { messageId } }),
    resumeMessageQueue: (conversationId: string) => call({ cmd: "resume_message_queue", args: { conversationId } }),
    async injectRunMessage(p: P<"inject_run_message", "deliveryMode">): Promise<void> {
      await call({
        cmd: "inject_run_message",
        args: {
          conversationId: p.conversationId,
          runId: p.runId ?? null,
          content: p.content,
          queuedMessageId: p.queuedMessageId ?? null,
          deliveryMode: p.deliveryMode ?? null,
        },
      });
    },
    clearRunQueue: (conversationId: string) => call({ cmd: "clear_run_queue", args: { conversationId } }),
    listConversationToolCalls: (conversationId: string) => call({ cmd: "list_conversation_tool_calls", args: { conversationId } }),
    runUserBash: (args: P<"run_user_bash", "excludeFromContext">) =>
      call({ cmd: "run_user_bash", args: { conversationId: args.conversationId, command: args.command, excludeFromContext: args.excludeFromContext ?? false } }),
    exportPiSessionHtml: (conversationId: string) => call({ cmd: "export_pi_session_html", args: { conversationId } }),
    listPiSkills: (conversationId: string | null = null) => call({ cmd: "list_pi_skills", args: { conversationId } }),
    listBrowserSpaces: () => call({ cmd: "list_browser_spaces" }),
    allocateBrowserSpace: (conversationId: string | null = null, profileId: string | null = null) =>
      call({ cmd: "allocate_browser_space", args: { conversationId, profileId } }),
    releaseBrowserSpace: (spaceId: string) => call({ cmd: "release_browser_space", args: { spaceId } }),
    async pickBrowserElement(spaceId: string) {
      return readPickedBrowserElement(await call({ cmd: "pick_browser_element", args: { spaceId } }));
    },
    executeBrowserScript: (req: A<"execute_browser_script">["req"]) => call({ cmd: "execute_browser_script", args: { req } }),
    listBrowserProfiles: () => call({ cmd: "list_browser_profiles" }),
    cancelBrowserExec: (spaceId: string) => call({ cmd: "cancel_browser_exec", args: { spaceId } }),
    listSitePermissions: (conversationId: string) => call({ cmd: "list_site_permissions", args: { conversationId } }),
    revokeSitePermission: (args: A<"revoke_site_permission">) => call({ cmd: "revoke_site_permission", args }),
    resolveAsk: (p: P<"resolve_ask", "note" | "decision">) =>
      call({ cmd: "resolve_ask", args: { requestId: p.requestId, approved: p.approved, note: p.note ?? null, decision: p.decision ?? null } }),
    listPendingAsks: () => call({ cmd: "list_pending_asks" }),
    listSshConfigAliases: () => call({ cmd: "list_ssh_config_aliases" }),
    listSshProfiles: () => call({ cmd: "list_ssh_profiles" }),
    saveSshProfile: (profile: A<"save_ssh_profile">["profile"]) => call({ cmd: "save_ssh_profile", args: { profile } }),
    deleteSshProfile: (profileId: string) => call({ cmd: "delete_ssh_profile", args: { profileId } }),
    connectSshProfile: (args: A<"connect_ssh_profile">) => call({ cmd: "connect_ssh_profile", args }),
    disconnectSshProfile: (profileId: string) => call({ cmd: "disconnect_ssh_profile", args: { profileId } }),
    addSshPortForward: (args: A<"add_ssh_port_forward">) => call({ cmd: "add_ssh_port_forward", args }),
    cancelSshPortForward: (args: A<"cancel_ssh_port_forward">) => call({ cmd: "cancel_ssh_port_forward", args }),
    executeSshCommand: (req: A<"execute_ssh_command">["req"]) => call({ cmd: "execute_ssh_command", args: { req } }),
    bindConversationSsh: (args: A<"bind_conversation_ssh">) => call({ cmd: "bind_conversation_ssh", args }),
    setSshRemoteDir: (args: A<"set_ssh_remote_dir">) => call({ cmd: "set_ssh_remote_dir", args }),
    listSshRemoteDir: (args: A<"list_ssh_remote_dir">) => call({ cmd: "list_ssh_remote_dir", args }),
    readSshRemoteFile: (args: A<"read_ssh_remote_file">) => call({ cmd: "read_ssh_remote_file", args }),
    getRunTrace: (p?: Partial<A<"get_run_trace">>) =>
      call({ cmd: "get_run_trace", args: { runId: p?.runId ?? null, conversationId: p?.conversationId ?? null, limit: p?.limit ?? null } }),
    reportClientLog: (entry: A<"report_client_log">["entry"]) => call({ cmd: "report_client_log", args: { entry } }),
    listPalaces: () => call({ cmd: "list_palaces" }),
    savePalace: (palace: A<"save_palace">["palace"]) => call({ cmd: "save_palace", args: { palace } }),
    deletePalace: (palaceId: string) => call({ cmd: "delete_palace", args: { palaceId } }),
    mountPalaces: (args: A<"mount_palaces">) => call({ cmd: "mount_palaces", args }),
    listMountedPalaces: (conversationId: string) => call({ cmd: "list_mounted_palaces", args: { conversationId } }),
    listMemories: (p: P<"list_memories", "room" | "query" | "limit">) =>
      call({ cmd: "list_memories", args: { palaceId: p.palaceId, room: p.room ?? null, query: p.query ?? null, limit: p.limit ?? null } }),
    rememberEntry: (p: P<"remember_entry", "conversationId" | "messageId" | "source">) =>
      call({
        cmd: "remember_entry",
        args: { palaceId: p.palaceId, room: p.room, content: p.content, conversationId: p.conversationId ?? null, messageId: p.messageId ?? null, source: p.source ?? "explicit_user" },
      }),
    deleteMemory: (args: A<"delete_memory">) => call({ cmd: "delete_memory", args }),
    exportPalace: (palaceId: string) => call({ cmd: "export_palace", args: { palaceId } }),
    importPalace: (args: A<"import_palace">) => call({ cmd: "import_palace", args }),
    rebuildPalaceIndex: (palaceId: string) => call({ cmd: "rebuild_palace_index", args: { palaceId } }),
    listPlugins: () => call({ cmd: "list_plugins" }),
    registerPluginManifest: (manifest: A<"register_plugin_manifest">["manifest"]) => call({ cmd: "register_plugin_manifest", args: { manifest } }),
    approvePluginStart: (pluginId: string) => call({ cmd: "approve_plugin_start", args: { pluginId } }),
    enablePluginTools: (pluginId: string) => call({ cmd: "enable_plugin_tools", args: { pluginId } }),
    disablePlugin: (pluginId: string) => call({ cmd: "disable_plugin", args: { pluginId } }),
    deletePlugin: (pluginId: string) => call({ cmd: "delete_plugin", args: { pluginId } }),
    setPluginToolAutoApprove: (args: A<"set_plugin_tool_auto_approve">) => call({ cmd: "set_plugin_tool_auto_approve", args }),
    listGuardRules: () => call({ cmd: "list_guard_rules" }),
    saveUserGuardRule: (rule: A<"save_user_guard_rule">["rule"]) => call({ cmd: "save_user_guard_rule", args: { rule } }),
    deleteUserGuardRule: (ruleId: string) => call({ cmd: "delete_user_guard_rule", args: { ruleId } }),
    saveRuleException: (exception: A<"save_rule_exception">["exception"]) => call({ cmd: "save_rule_exception", args: { exception } }),
    deleteRuleException: (exceptionId: string) => call({ cmd: "delete_rule_exception", args: { exceptionId } }),
    resetGuardRules: () => call({ cmd: "reset_guard_rules" }),
    listAgentRoles: () => call({ cmd: "list_agent_roles" }),
    saveCustomRole: (role: A<"save_custom_role">["role"]) => call({ cmd: "save_custom_role", args: { role } }),
    deleteCustomRole: (roleId: string) => call({ cmd: "delete_custom_role", args: { roleId } }),
    runDiagnose: () => call({ cmd: "run_diagnose" }),
    listStartupCleanupFailures: () => call({ cmd: "list_startup_cleanup_failures" }),
    submitFeedback: (p: P<"submit_feedback", "tags">) =>
      call({
        cmd: "submit_feedback",
        args: {
          title: p.title, description: p.description, errorCode: p.errorCode ?? null, sourceFile: p.sourceFile ?? null,
          sourceLine: p.sourceLine ?? null, modulePath: p.modulePath ?? null, runId: p.runId ?? null, conversationId: p.conversationId ?? null,
          tags: p.tags ?? [], contactEmail: p.contactEmail ?? null, uploadToGateway: p.uploadToGateway ?? null,
        },
      }),
    retryFeedbackUpload: (feedbackId: string, contactEmail: string | null = null) =>
      call({ cmd: "retry_feedback_upload", args: { feedbackId, contactEmail } }),
    listFeedback: (p?: A<"list_feedback">) =>
      call({ cmd: "list_feedback", args: { status: p?.status ?? null, tag: p?.tag ?? null, limit: p?.limit ?? null } }),
    updateFeedbackStatus: (feedbackId: string, status: A<"update_feedback_status">["status"]) =>
      call({ cmd: "update_feedback_status", args: { feedbackId, status } }),
    deleteFeedbackReport: (id: string) => call({ cmd: "delete_feedback_report", args: { id } }),
    getMonitorDashboard: (windowHours: number | null = null) => call({ cmd: "get_monitor_dashboard", args: { windowHours } }),
    listVersionMilestones: () => call({ cmd: "list_version_milestones" }),
    listScheduleJobs: () => call({ cmd: "list_schedule_jobs" }),
    saveScheduleJob: (job: A<"save_schedule_job">["job"]) => call({ cmd: "save_schedule_job", args: { job } }),
    deleteScheduleJob: (jobId: string) => call({ cmd: "delete_schedule_job", args: { jobId } }),
    toggleScheduleJob: (jobId: string, enabled: boolean) => call({ cmd: "toggle_schedule_job", args: { jobId, enabled } }),
    runScheduleJobNow: (jobId: string, input: string | null = null) => call({ cmd: "run_schedule_job_now", args: { jobId, input } }),
    listScheduleVersions: (jobId: string) => call({ cmd: "list_schedule_versions", args: { jobId } }),
    restoreScheduleVersion: (args: A<"restore_schedule_version">) => call({ cmd: "restore_schedule_version", args }),
    listScheduleRuns: (p?: A<"list_schedule_runs">) => call({ cmd: "list_schedule_runs", args: { jobId: p?.jobId ?? null, limit: p?.limit ?? null } }),
    listTodos: (p?: A<"list_todos">) => call({ cmd: "list_todos", args: { includeDone: p?.includeDone ?? null, tag: p?.tag ?? null } }),
    saveTodo: (todo: A<"save_todo">["todo"]) => call({ cmd: "save_todo", args: { todo } }),
    deleteTodo: (todoId: string) => call({ cmd: "delete_todo", args: { todoId } }),
    listWorkTasks: (p?: A<"list_work_tasks">) =>
      call({ cmd: "list_work_tasks", args: { status: p?.status ?? null, assignedRole: p?.assignedRole ?? null, tag: p?.tag ?? null } }),
    saveWorkTask: (task: A<"save_work_task">["task"]) => call({ cmd: "save_work_task", args: { task } }),
    deleteWorkTask: (taskId: string) => call({ cmd: "delete_work_task", args: { taskId } }),
    browseLocalDirectories: (path: string | null = null) => call({ cmd: "browse_local_directories", args: { path } }),
    pickNativeFolder: () => call({ cmd: "pick_native_folder" }),
    listWorkspaceMentions: (conversationId: string) => call({ cmd: "list_workspace_mentions", args: { conversationId } }),
    readWorkspaceMention: (conversationId: string, target: A<"read_workspace_mention">["target"]) => call({ cmd: "read_workspace_mention", args: { conversationId, target } }),
    listWorkspaceEntries: (conversationId: string, relDir: string | null, committed: boolean | null = null) =>
      call({ cmd: "list_workspace_entries", args: { conversationId, relDir, committed } }),
    readWorkspaceFile: (conversationId: string, relPath: string, committed: boolean | null = null) =>
      call({ cmd: "read_workspace_file", args: { conversationId, relPath, committed } }),
    writeWorkspaceFile: (conversationId: string, relPath: string, content: string, expectedRevision: string | null) =>
      call({ cmd: "write_workspace_file", args: { conversationId, relPath, content, expectedRevision } }),
    mutateWorkspaceEntry: (
      conversationId: string, op: A<"mutate_workspace_entry">["op"], relPath: string,
      targetRelPath: string | null, confirmRecursive: boolean | null,
    ) => call({ cmd: "mutate_workspace_entry", args: { conversationId, op, relPath, targetRelPath, confirmRecursive } }),
    initWorkspaceGit: (conversationId: string) => call({ cmd: "init_workspace_git", args: { conversationId } }),
    createWorkspace: (conversationId: string, name: string | null = null) => call({ cmd: "create_workspace", args: { conversationId, name } }),
    revealWorkspace: (conversationId: string) => call({ cmd: "reveal_workspace", args: { conversationId } }),
    bindWorkspace: (conversationId: string, workspaceRoot: string | null) => call({ cmd: "bind_workspace", args: { conversationId, workspaceRoot } }),
    getWorkspaceStatus: (conversationId: string) => call({ cmd: "get_workspace_status", args: { conversationId } }),
    createGitWorktree: (conversationId: string, branchName: string) => call({ cmd: "create_git_worktree", args: { conversationId, branchName } }),
    getGitDiff: (conversationId: string) => call({ cmd: "get_git_diff", args: { conversationId } }),
    getStructuredDiff: (conversationId: string, scope: "this_turn" | "conversation" | null = null, checkpointId: string | null = null) =>
      call({ cmd: "get_structured_diff", args: { conversationId, scope, checkpointId } }),
    createCheckpoint: (conversationId: string, label: string) => call({ cmd: "create_checkpoint", args: { conversationId, label } }),
    undoTurn: (conversationId: string) => call({ cmd: "undo_turn", args: { conversationId } }),
    redoTurn: (conversationId: string) => call({ cmd: "redo_turn", args: { conversationId } }),
    reviewHunk: (args: A<"review_hunk">) => call({ cmd: "review_hunk", args }),
    rollbackCheckpoint: (conversationId: string, checkpointId: string, truncateConversation: boolean | null = null) =>
      call({ cmd: "rollback_checkpoint", args: { conversationId, checkpointId, truncateConversation } }),
    revertCheckpointFile: (conversationId: string, checkpointId: string, filePath: string) =>
      call({ cmd: "revert_checkpoint_file", args: { conversationId, checkpointId, filePath } }),
    setConversationPermission: (conversationId: string, mode: A<"set_conversation_permission">["mode"]) =>
      call({ cmd: "set_conversation_permission", args: { conversationId, mode } }),
    executeTerminalCommand: (req: A<"execute_terminal_command">["req"]) => call({ cmd: "execute_terminal_command", args: { req } }),
    executeInteractiveTerminal: (args: A<"execute_interactive_terminal">) => call({ cmd: "execute_interactive_terminal", args }),
    listTerminalSessions: () => call({ cmd: "list_terminal_sessions" }),
    writeTerminal: (execId: string, input: string) => call({ cmd: "write_terminal", args: { execId, input } }),
    resizeTerminal: (execId: string, size: A<"resize_terminal">["size"]) => call({ cmd: "resize_terminal", args: { execId, size } }),
    detachTerminal: (execId: string) => call({ cmd: "detach_terminal", args: { execId } }),
    signalTerminal: (execId: string, signal: A<"signal_terminal">["signal"]) => call({ cmd: "signal_terminal", args: { execId, signal } }),
    cancelTerminalCommand: (execId: string) => call({ cmd: "cancel_terminal_command", args: { execId } }),
    getWorkflowState: (conversationId: string) => call({ cmd: "get_workflow_state", args: { conversationId } }),
    saveWorkflowPlan: (state: A<"save_workflow_plan">["state"]) => call({ cmd: "save_workflow_plan", args: { state } }),
    approveWorkflowPlan: (conversationId: string, expectedUpdatedAt: string) =>
      call({ cmd: "approve_workflow_plan", args: { conversationId, expectedUpdatedAt } }),
    runApprovedWorkflow: (conversationId: string, expectedUpdatedAt: string) =>
      call({ cmd: "run_approved_workflow", args: { conversationId, expectedUpdatedAt } }),
    advanceWorkflowStage: (conversationId: string, stage: A<"advance_workflow_stage">["stage"]) =>
      call({ cmd: "advance_workflow_stage", args: { conversationId, stage } }),
    listBackgroundTasks: () => call({ cmd: "list_background_tasks" }),
    cancelBackgroundTask: (taskId: string) => call({ cmd: "cancel_background_task", args: { taskId } }),
    listWorkspaceHooks: (conversationId: string) => call({ cmd: "list_workspace_hooks", args: { conversationId } }),
    approveWorkspaceHooks: (conversationId: string, configSha256: string) =>
      call({ cmd: "approve_workspace_hooks", args: { conversationId, configSha256 } }),
    generateCommitMessage: (conversationId: string, files: string[] = []) =>
      call({ cmd: "generate_commit_message", args: { conversationId, files } }),
    commitWorkspaceChanges: (p: P<"commit_workspace_changes", "body">) =>
      call({ cmd: "commit_workspace_changes", args: { conversationId: p.conversationId, subject: p.subject, body: p.body ?? "", files: p.files } }),
    pushWorkspaceBranch: (conversationId: string, options?: Pick<A<"push_workspace_branch">, "remote" | "branch">) =>
      call({ cmd: "push_workspace_branch", args: { conversationId, remote: options?.remote ?? null, branch: options?.branch ?? null } }),
    startPromptFanout: (conversationId: string, prompt: string, targets: string[]) =>
      call({ cmd: "start_prompt_fanout", args: { conversationId, prompt, targets } }),
    getFanoutSession: (p: A<"get_fanout_session">) =>
      call({ cmd: "get_fanout_session", args: { sessionId: p.sessionId ?? null, conversationId: p.conversationId ?? null } }),
    mergeFanoutBranch: (sessionId: string, branchId: string) => call({ cmd: "merge_fanout_branch", args: { sessionId, branchId } }),
    discardFanout: (sessionId: string) => call({ cmd: "discard_fanout", args: { sessionId } }),
    getComputerStatus: () => call({ cmd: "get_computer_status" }),
    listComputerWindows: (app: string | null = null) => call({ cmd: "list_computer_windows", args: { app } }),
    snapshotComputer: (req: A<"snapshot_computer">["req"]) => call({ cmd: "snapshot_computer", args: { req } }),
    stopComputerControl: () => call({ cmd: "stop_computer_control" }),
    captureComputerScreenshot: (req: A<"capture_computer_screenshot">["req"]) => call({ cmd: "capture_computer_screenshot", args: { req } }),
    checkNarrationEngine: () => call({ cmd: "check_narration_engine" }),
    renderNarration: (text: string) => call({ cmd: "render_narration", args: { text } }),
    checkTranscriptionEngine: () => call({ cmd: "check_transcription_engine" }),
    transcribeAudio: (wav: string) => call({ cmd: "transcribe_audio", args: { wav } }),
    checkVideoEncoder: () => call({ cmd: "check_video_encoder" }),
    beginVideoExport: (imageCount: number, totalMillis: number) => call({ cmd: "begin_video_export", args: { imageCount, totalMillis } }),
    appendVideoFrame: (exportId: string, millis: number, png: string) => call({ cmd: "append_video_frame", args: { exportId, millis, png } }),
    finishVideoExport: (exportId: string) => call({ cmd: "finish_video_export", args: { exportId } }),
    cancelVideoExport: (exportId: string) => call({ cmd: "cancel_video_export", args: { exportId } }),
    noexpAccountStatus: () => call({ cmd: "noexp_account_status" }),
    noexpSignInStart: (args: A<"noexp_sign_in_start">) => call({ cmd: "noexp_sign_in_start", args }),
    noexpSignInCancel: (loginId: string) => call({ cmd: "noexp_sign_in_cancel", args: { loginId } }),
    noexpSignInOpen: (loginId: string) => call({ cmd: "noexp_sign_in_open", args: { loginId } }),
    noexpAccountRefresh: () => call({ cmd: "noexp_account_refresh" }),
    noexpAccountSetup: (deviceName: string) => call({ cmd: "noexp_account_setup", args: { deviceName } }),
    noexpSignOut: (clearAppKey: boolean) => call({ cmd: "noexp_sign_out", args: { clearAppKey } }),
    openNoexpPage: (page: A<"open_noexp_page">["page"]) => call({ cmd: "open_noexp_page", args: { page } }),
  };
}

export const ipc = {
  ...createIpc(callCommand),
  async webShellLanMode(): Promise<boolean> {
    return isTauriRuntime() ? false : httpClient.lanMode();
  },
  async replayEvents(params: { runId?: string; sinceSeq?: number; sinceId?: number }) {
    return isTauriRuntime() ? { events: [], resyncRequired: true, headStreamId: 0 } : httpClient.replayEvents(params);
  },
  async listen<K extends HarnessEventName>(event: K, handler: (payload: HarnessEventPayload<K>) => void): Promise<UnlistenFn> {
    return isTauriRuntime() ? tauriListen<HarnessEventPayload<K>>(event, (ev) => handler(ev.payload)) : httpClient.listen(event, handler);
  },
};

/**
 * 职责：统一桌面（Tauri `invoke_command`）与 Web（`POST /api/command`）双模强类型 `ipc` 客户端与事件桥接。
 * 边界与依赖：依赖 `@/core/bindings`（`CommandArgsMap` / `CommandResultMap`）、`@/core/errors`、`./httpShell` 与 `@/core/slideDrafts`。
 * 核心不变量/约束：所有命令方法参数与返回值 100% 由生成绑定推导，零 `as any` 断言，失败统一包装为 `CommandError`。
 */
import { toCommandError } from "@/core/errors";
import { invoke } from "@tauri-apps/api/core";
import { listen as tauriListen, type UnlistenFn } from "@tauri-apps/api/event";
import type { Command, GlobalConfig, ModelSpec } from "@/core/bindings";
import {
  createHttpShellClient,
  type HarnessEventName,
  type HarnessEventPayload,
} from "@/core/transport/httpShell";
import { keepSlideDraftsOfMessages } from "@/core/slideDrafts";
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

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function readPickedBrowserElement(value: unknown): PickedBrowserElement {
  if (!isObject(value) || typeof value.cancelled !== "boolean") {
    throw new Error("pick_browser_element answered without a valid PickedBrowserElement object");
  }
  const text = (field: unknown): string | null => (typeof field === "string" ? field : null);
  return {
    cancelled: value.cancelled,
    tag: text(value.tag),
    screenshotBase64: text(value.screenshotBase64),
    untrustedQuote: text(value.untrustedQuote),
  };
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && ("__TAURI_INTERNALS__" in window || "__TAURI__" in window);
}

export function isGatewayConfigured(config: Pick<GlobalConfig, "apiKey" | "hasApiKey"> | null): boolean {
  return Boolean(config && (config.hasApiKey || config.apiKey.trim()));
}

export function getPreviewSandboxUrl(env?: { isTauri?: boolean; platform?: string }): string {
  if (!(env?.isTauri ?? isTauriRuntime())) return "/__preview_sandbox";
  const platform =
    env?.platform ??
    (typeof navigator !== "undefined" ? `${navigator.platform || ""} ${navigator.userAgent || ""}` : "");
  return /win/i.test(platform)
    ? "http://noexp-preview.localhost/sandbox"
    : "noexp-preview://localhost/sandbox";
}

const httpClient = createHttpShellClient();

const callCommand: CommandInvoker = async <C extends Command["cmd"]>(
  command: CommandOf<C>,
  options?: CommandOptions,
): Promise<CommandResult<C>> => {
  try {
    if (isTauriRuntime()) {
      return await invoke<CommandResult<C>>("invoke_command", { payload: command });
    }
    return await httpClient.sendCommand(command, options);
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
    ): Promise<GatewayTestResult> {
      const start = Date.now();
      try {
        const models = overrideConfig
          ? await call({
              cmd: "test_gateway_connection",
              args: { config: { ...(await call({ cmd: "get_config" })), ...overrideConfig } },
            })
          : await call({ cmd: "sync_gateway_models" });
        return { ok: true, latencyMs: Math.max(1, Date.now() - start), modelCount: models.length, models };
      } catch (error) {
        return { ok: false, latencyMs: Math.max(1, Date.now() - start), modelCount: 0, models: [], error };
      }
    },
    listSkills: () => call({ cmd: "list_skills" }),
    saveSkill: (skill: A<"save_skill">["skill"]) => call({ cmd: "save_skill", args: { skill } }),
    deleteSkill: (skillId: A<"delete_skill">["skillId"]) => call({ cmd: "delete_skill", args: { skillId } }),
    importSkills: (skills: A<"import_skills">["skills"]) => call({ cmd: "import_skills", args: { skills } }),
    updateConversationTags: (
      conversationId: A<"update_conversation_tags">["conversationId"],
      tags: A<"update_conversation_tags">["tags"],
    ) => call({ cmd: "update_conversation_tags", args: { conversationId, tags } }),
    listConversations: (query: A<"list_conversations">["query"] = null) =>
      call({ cmd: "list_conversations", args: { query } }),
    createConversation: (
      params: Partial<Pick<A<"create_conversation">, "title" | "skillId" | "workspaceRoot">> & {
        model?: A<"create_conversation">["activeModel"];
      },
    ) =>
      call({
        cmd: "create_conversation",
        args: {
          title: params.title ?? null,
          activeModel: params.model ?? null,
          skillId: params.skillId ?? null,
          workspaceRoot: params.workspaceRoot ?? null,
        },
      }),
    async renameConversation(conversationId: string, title: string) {
      const clean = title.trim();
      return clean ? call({ cmd: "rename_conversation", args: { conversationId, title: clean } }) : null;
    },
    deleteConversation: (conversationId: A<"delete_conversation">["conversationId"]) =>
      call({ cmd: "delete_conversation", args: { conversationId } }),
    updateConversationSkill: (args: A<"update_conversation_skill">) =>
      call({ cmd: "update_conversation_skill", args }),
    async updateConversationModel(conversationId: string, model: string) {
      const clean = model.trim();
      return clean ? call({ cmd: "update_conversation_model", args: { conversationId, model: clean } }) : null;
    },
    compactConversation: (args: A<"compact_conversation">) => call({ cmd: "compact_conversation", args }),
    cancelCompaction: (conversationId: A<"cancel_compaction">["conversationId"]) =>
      call({ cmd: "cancel_compaction", args: { conversationId } }),
    async getConversationTree(conversationId: A<"get_conversation_tree">["conversationId"]) {
      const view = await call({ cmd: "get_conversation_tree", args: { conversationId } });
      keepSlideDraftsOfMessages(view.conversation.id, Object.keys(view.nodes));
      return view;
    },
    saveConversationDraft: (args: A<"save_conversation_draft">, options?: CommandOptions) =>
      call({ cmd: "save_conversation_draft", args }, options),
    switchBranch: (args: A<"switch_branch">) => call({ cmd: "switch_branch", args }),
    forkConversation: (args: A<"fork_conversation">) => call({ cmd: "fork_conversation", args }),
    setMessageMuted: (args: A<"set_message_muted">) => call({ cmd: "set_message_muted", args }),
    getTokenBudget: (conversationId: A<"get_token_budget">["conversationId"]) =>
      call({ cmd: "get_token_budget", args: { conversationId } }),
    listCompactionSegments: (conversationId: A<"list_compaction_segments">["conversationId"]) =>
      call({ cmd: "list_compaction_segments", args: { conversationId } }),
    restoreCompactedSegment: (args: A<"restore_compacted_segment">) =>
      call({ cmd: "restore_compacted_segment", args }),
    fetchStoredOutput: (
      refId: A<"fetch_stored_output">["refId"],
      conversationId: A<"fetch_stored_output">["conversationId"] = null,
    ) => call({ cmd: "fetch_stored_output", args: { refId, conversationId } }),
    enhancePrompt: (p: P<"enhance_prompt", "skillId" | "modelId">) =>
      call({
        cmd: "enhance_prompt",
        args: { rawPrompt: p.rawPrompt, skillId: p.skillId ?? null, modelId: p.modelId ?? null },
      }),
    sendMessage: (req: A<"send_message">["req"]) => call({ cmd: "send_message", args: { req } }),
    retryMessageWithModel: (req: A<"retry_message_with_model">["req"]) =>
      call({ cmd: "retry_message_with_model", args: { req } }),
    cancelRun: (runId: A<"cancel_run">["runId"]) => call({ cmd: "cancel_run", args: { runId } }),
    listGroupBots: (conversationId: A<"list_group_bots">["conversationId"]) =>
      call({ cmd: "list_group_bots", args: { conversationId } }),
    saveGroupBots: (conversationId: string, bots: A<"save_group_bots">["bots"]) =>
      call({ cmd: "save_group_bots", args: { conversationId, bots } }),
    sendGroupMessage: (req: A<"send_group_message">["req"]) =>
      call({ cmd: "send_group_message", args: { req } }),
    cancelGroupRound: (roundId: A<"cancel_group_round">["roundId"]) =>
      call({ cmd: "cancel_group_round", args: { roundId } }),
    listQueuedMessages: (conversationId: A<"list_queued_messages">["conversationId"]) =>
      call({ cmd: "list_queued_messages", args: { conversationId } }),
    enqueueMessage: (p: P<"enqueue_message", "attachments">) =>
      call({
        cmd: "enqueue_message",
        args: { conversationId: p.conversationId, content: p.content, attachments: p.attachments ?? [] },
      }),
    updateQueuedMessage: (args: A<"update_queued_message">) =>
      call({ cmd: "update_queued_message", args: { messageId: args.messageId, content: args.content } }),
    deleteQueuedMessage: (messageId: A<"delete_queued_message">["messageId"]) =>
      call({ cmd: "delete_queued_message", args: { messageId } }),
    resumeMessageQueue: (conversationId: A<"resume_message_queue">["conversationId"]) =>
      call({ cmd: "resume_message_queue", args: { conversationId } }),
    async injectRunMessage(p: A<"inject_run_message">): Promise<void> {
      await call({
        cmd: "inject_run_message",
        args: {
          conversationId: p.conversationId,
          runId: p.runId ?? null,
          content: p.content,
          queuedMessageId: p.queuedMessageId ?? null,
        },
      });
    },
    listBrowserSpaces: () => call({ cmd: "list_browser_spaces" }),
    allocateBrowserSpace: (
      conversationId: A<"allocate_browser_space">["conversationId"] = null,
      profileId: A<"allocate_browser_space">["profileId"] = null,
    ) => call({ cmd: "allocate_browser_space", args: { conversationId, profileId } }),
    releaseBrowserSpace: (spaceId: A<"release_browser_space">["spaceId"]) =>
      call({ cmd: "release_browser_space", args: { spaceId } }),
    async pickBrowserElement(spaceId: A<"pick_browser_element">["spaceId"]) {
      return readPickedBrowserElement(await call({ cmd: "pick_browser_element", args: { spaceId } }));
    },
    executeBrowserScript: (req: A<"execute_browser_script">["req"]) =>
      call({ cmd: "execute_browser_script", args: { req } }),
    listBrowserProfiles: () => call({ cmd: "list_browser_profiles" }),
    cancelBrowserExec: (spaceId: A<"cancel_browser_exec">["spaceId"]) =>
      call({ cmd: "cancel_browser_exec", args: { spaceId } }),
    listSitePermissions: (conversationId: A<"list_site_permissions">["conversationId"]) =>
      call({ cmd: "list_site_permissions", args: { conversationId } }),
    revokeSitePermission: (args: A<"revoke_site_permission">) => call({ cmd: "revoke_site_permission", args }),
    resolveAsk: (p: P<"resolve_ask", "note" | "decision">) =>
      call({
        cmd: "resolve_ask",
        args: {
          requestId: p.requestId,
          approved: p.approved,
          note: p.note ?? null,
          decision: p.decision ?? null,
        },
      }),
    listPendingAsks: () => call({ cmd: "list_pending_asks" }),
    listSshConfigAliases: () => call({ cmd: "list_ssh_config_aliases" }),
    listSshProfiles: () => call({ cmd: "list_ssh_profiles" }),
    saveSshProfile: (profile: A<"save_ssh_profile">["profile"]) =>
      call({ cmd: "save_ssh_profile", args: { profile } }),
    deleteSshProfile: (profileId: A<"delete_ssh_profile">["profileId"]) =>
      call({ cmd: "delete_ssh_profile", args: { profileId } }),
    connectSshProfile: (args: A<"connect_ssh_profile">) => call({ cmd: "connect_ssh_profile", args }),
    disconnectSshProfile: (profileId: A<"disconnect_ssh_profile">["profileId"]) =>
      call({ cmd: "disconnect_ssh_profile", args: { profileId } }),
    addSshPortForward: (args: A<"add_ssh_port_forward">) => call({ cmd: "add_ssh_port_forward", args }),
    cancelSshPortForward: (args: A<"cancel_ssh_port_forward">) => call({ cmd: "cancel_ssh_port_forward", args }),
    executeSshCommand: (req: A<"execute_ssh_command">["req"]) =>
      call({ cmd: "execute_ssh_command", args: { req } }),
    bindConversationSsh: (args: A<"bind_conversation_ssh">) => call({ cmd: "bind_conversation_ssh", args }),
    setSshRemoteDir: (args: A<"set_ssh_remote_dir">) => call({ cmd: "set_ssh_remote_dir", args }),
    listSshRemoteDir: (args: A<"list_ssh_remote_dir">) => call({ cmd: "list_ssh_remote_dir", args }),
    readSshRemoteFile: (args: A<"read_ssh_remote_file">) => call({ cmd: "read_ssh_remote_file", args }),
    getRunTrace: (p?: Partial<A<"get_run_trace">>) =>
      call({
        cmd: "get_run_trace",
        args: { runId: p?.runId ?? null, conversationId: p?.conversationId ?? null, limit: p?.limit ?? null },
      }),
    reportClientLog: (entry: A<"report_client_log">["entry"]) =>
      call({ cmd: "report_client_log", args: { entry } }),
    listPalaces: () => call({ cmd: "list_palaces" }),
    savePalace: (palace: A<"save_palace">["palace"]) => call({ cmd: "save_palace", args: { palace } }),
    deletePalace: (palaceId: A<"delete_palace">["palaceId"]) =>
      call({ cmd: "delete_palace", args: { palaceId } }),
    mountPalaces: (args: A<"mount_palaces">) => call({ cmd: "mount_palaces", args }),
    listMountedPalaces: (conversationId: A<"list_mounted_palaces">["conversationId"]) =>
      call({ cmd: "list_mounted_palaces", args: { conversationId } }),
    listMemories: (p: P<"list_memories", "room" | "query" | "limit">) =>
      call({
        cmd: "list_memories",
        args: { palaceId: p.palaceId, room: p.room ?? null, query: p.query ?? null, limit: p.limit ?? null },
      }),
    rememberEntry: (p: P<"remember_entry", "conversationId" | "messageId" | "source">) =>
      call({
        cmd: "remember_entry",
        args: {
          palaceId: p.palaceId,
          room: p.room,
          content: p.content,
          conversationId: p.conversationId ?? null,
          messageId: p.messageId ?? null,
          source: p.source ?? "explicit_user",
        },
      }),
    deleteMemory: (args: A<"delete_memory">) => call({ cmd: "delete_memory", args }),
    exportPalace: (palaceId: A<"export_palace">["palaceId"]) =>
      call({ cmd: "export_palace", args: { palaceId } }),
    importPalace: (args: A<"import_palace">) => call({ cmd: "import_palace", args }),
    rebuildPalaceIndex: (palaceId: A<"rebuild_palace_index">["palaceId"]) =>
      call({ cmd: "rebuild_palace_index", args: { palaceId } }),
    listPlugins: () => call({ cmd: "list_plugins" }),
    registerPluginManifest: (manifest: A<"register_plugin_manifest">["manifest"]) =>
      call({ cmd: "register_plugin_manifest", args: { manifest } }),
    approvePluginStart: (pluginId: A<"approve_plugin_start">["pluginId"]) =>
      call({ cmd: "approve_plugin_start", args: { pluginId } }),
    enablePluginTools: (pluginId: A<"enable_plugin_tools">["pluginId"]) =>
      call({ cmd: "enable_plugin_tools", args: { pluginId } }),
    disablePlugin: (pluginId: A<"disable_plugin">["pluginId"]) =>
      call({ cmd: "disable_plugin", args: { pluginId } }),
    deletePlugin: (pluginId: A<"delete_plugin">["pluginId"]) =>
      call({ cmd: "delete_plugin", args: { pluginId } }),
    setPluginToolAutoApprove: (args: A<"set_plugin_tool_auto_approve">) =>
      call({ cmd: "set_plugin_tool_auto_approve", args }),
    listGuardRules: () => call({ cmd: "list_guard_rules" }),
    saveUserGuardRule: (rule: A<"save_user_guard_rule">["rule"]) =>
      call({ cmd: "save_user_guard_rule", args: { rule } }),
    deleteUserGuardRule: (ruleId: A<"delete_user_guard_rule">["ruleId"]) =>
      call({ cmd: "delete_user_guard_rule", args: { ruleId } }),
    saveRuleException: (exception: A<"save_rule_exception">["exception"]) =>
      call({ cmd: "save_rule_exception", args: { exception } }),
    deleteRuleException: (exceptionId: A<"delete_rule_exception">["exceptionId"]) =>
      call({ cmd: "delete_rule_exception", args: { exceptionId } }),
    resetGuardRules: () => call({ cmd: "reset_guard_rules" }),
    listAgentRoles: () => call({ cmd: "list_agent_roles" }),
    saveCustomRole: (role: A<"save_custom_role">["role"]) => call({ cmd: "save_custom_role", args: { role } }),
    deleteCustomRole: (roleId: A<"delete_custom_role">["roleId"]) =>
      call({ cmd: "delete_custom_role", args: { roleId } }),
    runDiagnose: () => call({ cmd: "run_diagnose" }),
    listStartupCleanupFailures: () => call({ cmd: "list_startup_cleanup_failures" }),
    submitFeedback: (p: P<"submit_feedback", "tags">) =>
      call({
        cmd: "submit_feedback",
        args: {
          title: p.title,
          description: p.description,
          errorCode: p.errorCode ?? null,
          sourceFile: p.sourceFile ?? null,
          sourceLine: p.sourceLine ?? null,
          modulePath: p.modulePath ?? null,
          runId: p.runId ?? null,
          conversationId: p.conversationId ?? null,
          tags: p.tags ?? [],
        },
      }),
    listFeedback: (p?: A<"list_feedback">) =>
      call({
        cmd: "list_feedback",
        args: { status: p?.status ?? null, tag: p?.tag ?? null, limit: p?.limit ?? null },
      }),
    updateFeedbackStatus: (
      feedbackId: A<"update_feedback_status">["feedbackId"],
      status: A<"update_feedback_status">["status"],
    ) => call({ cmd: "update_feedback_status", args: { feedbackId, status } }),
    getMonitorDashboard: (windowHours: A<"get_monitor_dashboard">["windowHours"] = null) =>
      call({ cmd: "get_monitor_dashboard", args: { windowHours } }),
    getCodeMetrics: () => call({ cmd: "get_code_metrics" }),
    listVersionMilestones: () => call({ cmd: "list_version_milestones" }),
    listScheduleJobs: () => call({ cmd: "list_schedule_jobs" }),
    saveScheduleJob: (job: A<"save_schedule_job">["job"]) => call({ cmd: "save_schedule_job", args: { job } }),
    deleteScheduleJob: (jobId: A<"delete_schedule_job">["jobId"]) =>
      call({ cmd: "delete_schedule_job", args: { jobId } }),
    toggleScheduleJob: (jobId: string, enabled: boolean) =>
      call({ cmd: "toggle_schedule_job", args: { jobId, enabled } }),
    runScheduleJobNow: (jobId: string, input: string | null = null) =>
      call({ cmd: "run_schedule_job_now", args: { jobId, input } }),
    listScheduleVersions: (jobId: A<"list_schedule_versions">["jobId"]) =>
      call({ cmd: "list_schedule_versions", args: { jobId } }),
    restoreScheduleVersion: (args: A<"restore_schedule_version">) =>
      call({ cmd: "restore_schedule_version", args }),
    listScheduleRuns: (p?: A<"list_schedule_runs">) =>
      call({ cmd: "list_schedule_runs", args: { jobId: p?.jobId ?? null, limit: p?.limit ?? null } }),
    listTodos: (p?: A<"list_todos">) =>
      call({ cmd: "list_todos", args: { includeDone: p?.includeDone ?? null, tag: p?.tag ?? null } }),
    saveTodo: (todo: A<"save_todo">["todo"]) => call({ cmd: "save_todo", args: { todo } }),
    deleteTodo: (todoId: A<"delete_todo">["todoId"]) => call({ cmd: "delete_todo", args: { todoId } }),
    listWorkTasks: (p?: A<"list_work_tasks">) =>
      call({
        cmd: "list_work_tasks",
        args: { status: p?.status ?? null, assignedRole: p?.assignedRole ?? null, tag: p?.tag ?? null },
      }),
    saveWorkTask: (task: A<"save_work_task">["task"]) => call({ cmd: "save_work_task", args: { task } }),
    deleteWorkTask: (taskId: A<"delete_work_task">["taskId"]) =>
      call({ cmd: "delete_work_task", args: { taskId } }),
    browseLocalDirectories: (path: A<"browse_local_directories">["path"] = null) =>
      call({ cmd: "browse_local_directories", args: { path } }),
    pickNativeFolder: () => call({ cmd: "pick_native_folder" }),
    listWorkspaceEntries: (
      conversationId: string,
      relDir: A<"list_workspace_entries">["relDir"],
      committed: A<"list_workspace_entries">["committed"] = null,
    ) => call({ cmd: "list_workspace_entries", args: { conversationId, relDir, committed } }),
    readWorkspaceFile: (
      conversationId: string,
      relPath: string,
      committed: A<"read_workspace_file">["committed"] = null,
    ) => call({ cmd: "read_workspace_file", args: { conversationId, relPath, committed } }),
    writeWorkspaceFile: (
      conversationId: string,
      relPath: string,
      content: string,
      expectedRevision: A<"write_workspace_file">["expectedRevision"],
    ) => call({ cmd: "write_workspace_file", args: { conversationId, relPath, content, expectedRevision } }),
    mutateWorkspaceEntry: (
      conversationId: string,
      op: A<"mutate_workspace_entry">["op"],
      relPath: string,
      targetRelPath: A<"mutate_workspace_entry">["targetRelPath"],
      confirmRecursive: A<"mutate_workspace_entry">["confirmRecursive"],
    ) =>
      call({
        cmd: "mutate_workspace_entry",
        args: { conversationId, op, relPath, targetRelPath, confirmRecursive },
      }),
    initWorkspaceGit: (conversationId: string) =>
      call({ cmd: "init_workspace_git", args: { conversationId } }),
    createWorkspace: (conversationId: string, name: string | null = null) =>
      call({ cmd: "create_workspace", args: { conversationId, name } }),
    revealWorkspace: (conversationId: string) => call({ cmd: "reveal_workspace", args: { conversationId } }),
    bindWorkspace: (conversationId: string, workspaceRoot: A<"bind_workspace">["workspaceRoot"]) =>
      call({ cmd: "bind_workspace", args: { conversationId, workspaceRoot } }),
    getWorkspaceStatus: (conversationId: string) =>
      call({ cmd: "get_workspace_status", args: { conversationId } }),
    createGitWorktree: (conversationId: string, branchName: string) =>
      call({ cmd: "create_git_worktree", args: { conversationId, branchName } }),
    getGitDiff: (conversationId: string) => call({ cmd: "get_git_diff", args: { conversationId } }),
    getStructuredDiff: (
      conversationId: string,
      scope: "this_turn" | "conversation" | null = null,
      checkpointId: string | null = null,
    ) => call({ cmd: "get_structured_diff", args: { conversationId, scope, checkpointId } }),
    createCheckpoint: (conversationId: string, label: string) =>
      call({ cmd: "create_checkpoint", args: { conversationId, label } }),
    rollbackCheckpoint: (
      conversationId: string,
      checkpointId: string,
      truncateConversation: boolean | null = null,
    ) => call({ cmd: "rollback_checkpoint", args: { conversationId, checkpointId, truncateConversation } }),
    revertCheckpointFile: (conversationId: string, checkpointId: string, filePath: string) =>
      call({ cmd: "revert_checkpoint_file", args: { conversationId, checkpointId, filePath } }),
    setConversationPermission: (conversationId: string, mode: A<"set_conversation_permission">["mode"]) =>
      call({ cmd: "set_conversation_permission", args: { conversationId, mode } }),
    executeTerminalCommand: (req: A<"execute_terminal_command">["req"]) =>
      call({ cmd: "execute_terminal_command", args: { req } }),
    cancelTerminalCommand: (execId: string) => call({ cmd: "cancel_terminal_command", args: { execId } }),
    getWorkflowState: (conversationId: string) => call({ cmd: "get_workflow_state", args: { conversationId } }),
    saveWorkflowPlan: (state: A<"save_workflow_plan">["state"]) =>
      call({ cmd: "save_workflow_plan", args: { state } }),
    approveWorkflowPlan: (conversationId: string, expectedUpdatedAt: string) =>
      call({ cmd: "approve_workflow_plan", args: { conversationId, expectedUpdatedAt } }),
    runApprovedWorkflow: (conversationId: string, expectedUpdatedAt: string) =>
      call({ cmd: "run_approved_workflow", args: { conversationId, expectedUpdatedAt } }),
    advanceWorkflowStage: (conversationId: string, stage: A<"advance_workflow_stage">["stage"]) =>
      call({ cmd: "advance_workflow_stage", args: { conversationId, stage } }),
    listBackgroundTasks: () => call({ cmd: "list_background_tasks" }),
    cancelBackgroundTask: (taskId: string) => call({ cmd: "cancel_background_task", args: { taskId } }),
    listWorkspaceHooks: (conversationId: string) =>
      call({ cmd: "list_workspace_hooks", args: { conversationId } }),
    approveWorkspaceHooks: (conversationId: string, configSha256: string) =>
      call({ cmd: "approve_workspace_hooks", args: { conversationId, configSha256 } }),
    generateCommitMessage: (conversationId: string, files: string[] = []) =>
      call({ cmd: "generate_commit_message", args: { conversationId, files } }),
    commitWorkspaceChanges: (p: P<"commit_workspace_changes", "body">) =>
      call({
        cmd: "commit_workspace_changes",
        args: { conversationId: p.conversationId, subject: p.subject, body: p.body ?? "", files: p.files },
      }),
    pushWorkspaceBranch: (
      conversationId: string,
      options?: Pick<A<"push_workspace_branch">, "remote" | "branch">,
    ) =>
      call({
        cmd: "push_workspace_branch",
        args: { conversationId, remote: options?.remote ?? null, branch: options?.branch ?? null },
      }),
    startPromptFanout: (conversationId: string, prompt: string, targets: string[]) =>
      call({ cmd: "start_prompt_fanout", args: { conversationId, prompt, targets } }),
    getFanoutSession: (p: A<"get_fanout_session">) =>
      call({
        cmd: "get_fanout_session",
        args: { sessionId: p.sessionId ?? null, conversationId: p.conversationId ?? null },
      }),
    mergeFanoutBranch: (sessionId: string, branchId: string) =>
      call({ cmd: "merge_fanout_branch", args: { sessionId, branchId } }),
    discardFanout: (sessionId: string) => call({ cmd: "discard_fanout", args: { sessionId } }),
    getComputerStatus: () => call({ cmd: "get_computer_status" }),
    listComputerWindows: (app: A<"list_computer_windows">["app"] = null) =>
      call({ cmd: "list_computer_windows", args: { app } }),
    snapshotComputer: (req: A<"snapshot_computer">["req"]) =>
      call({ cmd: "snapshot_computer", args: { req } }),
    stopComputerControl: () => call({ cmd: "stop_computer_control" }),
    captureComputerScreenshot: (req: A<"capture_computer_screenshot">["req"]) =>
      call({ cmd: "capture_computer_screenshot", args: { req } }),
    checkNarrationEngine: () => call({ cmd: "check_narration_engine" }),
    renderNarration: (text: string) => call({ cmd: "render_narration", args: { text } }),
    checkTranscriptionEngine: () => call({ cmd: "check_transcription_engine" }),
    transcribeAudio: (wav: string) => call({ cmd: "transcribe_audio", args: { wav } }),
    checkVideoEncoder: () => call({ cmd: "check_video_encoder" }),
    beginVideoExport: (imageCount: number, totalMillis: number) =>
      call({ cmd: "begin_video_export", args: { imageCount, totalMillis } }),
    appendVideoFrame: (exportId: string, millis: number, png: string) =>
      call({ cmd: "append_video_frame", args: { exportId, millis, png } }),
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
    if (isTauriRuntime()) return { events: [], resyncRequired: true, headStreamId: 0 };
    return httpClient.replayEvents(params);
  },
  async listen<K extends HarnessEventName>(
    event: K,
    handler: (payload: HarnessEventPayload<K>) => void,
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return tauriListen<HarnessEventPayload<K>>(event, (ev) => handler(ev.payload));
    }
    return httpClient.listen(event, handler);
  },
};

import { toCommandError } from "@/core/errors";
import { invoke } from "@tauri-apps/api/core";
import { listen as tauriListen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AgentRoleInfo,
  AskRequest,
  BrowserExecResult,
  BrowserProfileInfo,
  BrowserSpaceState,
  Command,
  CompactionSegment,
  Conversation,
  ConversationPalaceMount,
  ConversationTreeView,
  CustomRoleConfig,
  DiagnoseReport,
  GlobalConfig,
  GuardRuleException,
  GuardRulesSnapshot,
  MemoryEntry,
  ModelSpec,
  StoredOutput,
  PalaceConfig,
  ListedPlugin,
  PluginRecord,
  PromptEnhanceResult,
  RunStartedResponse,
  RunTraceEvent,
  Skill,
  SitePermission,
  SshConfigAlias,
  SshExecResult,
  SshHostSummary,
  SshRemoteFile,
  SshRemoteListing,
  StartupCleanupFailure,
  StoredChatDraft,
  TokenBudget,
  UserGuardRule,
} from "@/core/bindings";
import {
  createHttpShellClient,
  type HarnessEventName,
  type HarnessEventPayload,
} from "@/core/transport/httpShell";
import { createAccountTransport } from "@/core/transport/accountCommands";
import { createDiagnosticsTransport } from "@/core/transport/diagnosticsCommands";
import { createQueueTransport } from "@/core/transport/queueCommands";
import { createGroupTransport } from "@/core/transport/groupCommands";
import { createSkillsTransport } from "@/core/transport/skillsCommands";
import { createTasksTransport } from "@/core/transport/tasksCommands";
import { createWorkspaceTransport } from "@/core/transport/workspaceCommands";
import { createComputerTransport } from "@/core/transport/computerCommands";
import { createStudioTransport } from "@/core/transport/studioCommands";
import { keepSlideDraftsOfMessages } from "@/core/slideDrafts";
import type {
  CommandArgs as Args,
  CommandInvoker,
  CommandOf,
  CommandOptions,
  CommandParams,
  CommandResult,
} from "@/core/transport/types";

export type { HarnessEventName, HarnessEventPayload };

export interface GatewayTestResult {
  ok: boolean;
  latencyMs: number;
  modelCount: number;
  models: ModelSpec[];
  /** The raw failure, shown through `describeAppError`. */
  error?: unknown;
}

/** The fields of a picked page element the composer uses. */
export interface PickedBrowserElement {
  cancelled: boolean;
  tag: string | null;
  screenshotBase64: string | null;
  untrustedQuote: string | null;
}

/**
 * `pick_browser_element` answers with the browser driver's untyped JSON (`CommandResultMap`
 * types it `unknown`), so its shape is checked here rather than assumed.
 */
function readPickedBrowserElement(value: unknown): PickedBrowserElement {
  if (!value || typeof value !== "object") {
    throw new Error("pick_browser_element answered with something other than an object");
  }
  const rec = value as Record<string, unknown>;
  if (typeof rec.cancelled !== "boolean") {
    throw new Error("pick_browser_element answered without a boolean 'cancelled' field");
  }
  const text = (field: unknown): string | null => (typeof field === "string" ? field : null);
  return {
    cancelled: rec.cancelled,
    tag: text(rec.tag),
    screenshotBase64: text(rec.screenshotBase64),
    untrustedQuote: text(rec.untrustedQuote),
  };
}

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
}

export function isGatewayConfigured(
  config: Pick<GlobalConfig, "apiKey" | "hasApiKey"> | null,
): boolean {
  // The build fixes the gateway (GW-01, ADR-016); only the key decides whether it is usable.
  return !!config && Boolean(config.hasApiKey || config.apiKey.trim());
}

export function getPreviewSandboxUrl(env?: {
  isTauri?: boolean;
  platform?: string;
}): string {
  const inTauri = env?.isTauri ?? isTauriRuntime();
  if (!inTauri) {
    return "/__preview_sandbox";
  }
  const platform =
    env?.platform ??
    (typeof navigator !== "undefined"
      ? `${navigator.platform || ""} ${navigator.userAgent || ""}`
      : "");
  if (/win/i.test(platform)) {
    return "http://noexp-preview.localhost/sandbox";
  }
  return "noexp-preview://localhost/sandbox";
}

const httpClient = createHttpShellClient();

/**
 * The one command path. Both shells receive the same `{ cmd, args }` envelope: the desktop
 * window through its single Tauri command `invoke_command`, the Web shell through
 * `POST /api/command`; the backend dispatches both through the same command registry.
 */
const callCommand: CommandInvoker = async <C extends Command["cmd"]>(
  command: CommandOf<C>,
  options?: CommandOptions,
): Promise<CommandResult<C>> => {
  try {
    if (isTauriRuntime()) {
      return await invoke<CommandResult<C>>("invoke_command", { payload: command });
    }
    return await httpClient.sendCommand<CommandResult<C>>(command, options);
  } catch (rejection) {
    throw toCommandError(rejection);
  }
};

export const ipc = {
  async getConfig(): Promise<GlobalConfig> {
    return callCommand({ cmd: "get_config" });
  },

  async saveConfig(config: Args<"save_config">["config"]): Promise<GlobalConfig> {
    return callCommand({ cmd: "save_config", args: { config } });
  },

  async syncGatewayModels(): Promise<ModelSpec[]> {
    return callCommand({ cmd: "sync_gateway_models" });
  },

  async testGatewayConnection(
    overrideConfig?: Partial<Args<"test_gateway_connection">["config"]>,
  ): Promise<GatewayTestResult> {
    const start = Date.now();
    try {
      let models: ModelSpec[];
      if (overrideConfig) {
        const baseCfg = await ipc.getConfig();
        const draft: Args<"test_gateway_connection">["config"] = {
          ...baseCfg,
          ...overrideConfig,
        };
        models = await callCommand({
          cmd: "test_gateway_connection",
          args: { config: draft },
        });
      } else {
        models = await ipc.syncGatewayModels();
      }
      return {
        ok: true,
        latencyMs: Math.max(1, Date.now() - start),
        modelCount: models.length,
        models,
      };
    } catch (err) {
      return {
        ok: false,
        latencyMs: Math.max(1, Date.now() - start),
        modelCount: 0,
        models: [],
        error: err,
      };
    }
  },

  async listSkills(): Promise<Skill[]> {
    return callCommand({ cmd: "list_skills" });
  },

  async listConversations(
    query: Args<"list_conversations">["query"] = null,
  ): Promise<Conversation[]> {
    return callCommand({
      cmd: "list_conversations",
      args: { query },
    });
  },

  async createConversation(
    params: Partial<Pick<Args<"create_conversation">, "title" | "skillId" | "workspaceRoot">> & {
      model?: Args<"create_conversation">["activeModel"];
    },
  ): Promise<Conversation> {
    const title = params.title ?? null;
    const model = params.model ?? null;
    const skillId = params.skillId ?? null;
    const workspaceRoot = params.workspaceRoot ?? null;
    return callCommand({
      cmd: "create_conversation",
      args: { title, activeModel: model, skillId, workspaceRoot },
    });
  },

  async renameConversation(
    conversationId: Args<"rename_conversation">["conversationId"],
    title: Args<"rename_conversation">["title"],
  ): Promise<Conversation | null> {
    const clean = title.trim();
    if (!clean) return null;
    return callCommand({
      cmd: "rename_conversation",
      args: { conversationId, title: clean },
    });
  },

  async deleteConversation(
    conversationId: Args<"delete_conversation">["conversationId"],
  ): Promise<boolean> {
    return callCommand({
      cmd: "delete_conversation",
      args: { conversationId },
    });
  },

  async updateConversationSkill(params: Args<"update_conversation_skill">): Promise<Conversation> {
    return callCommand({
      cmd: "update_conversation_skill",
      args: params,
    });
  },

  async updateConversationModel(
    conversationId: Args<"update_conversation_model">["conversationId"],
    model: Args<"update_conversation_model">["model"],
  ): Promise<Conversation | null> {
    const clean = model.trim();
    if (!clean) return null;
    return callCommand({
      cmd: "update_conversation_model",
      args: { conversationId, model: clean },
    });
  },

  /** The one command behind `/compact [instructions]` and the compact button (CTX-UX-01). */
  async compactConversation(
    params: Args<"compact_conversation">,
  ): Promise<ConversationTreeView> {
    return callCommand({
      cmd: "compact_conversation",
      args: params,
    });
  },

  async cancelCompaction(
    conversationId: Args<"cancel_compaction">["conversationId"],
  ): Promise<boolean> {
    return callCommand({
      cmd: "cancel_compaction",
      args: { conversationId },
    });
  },

  async getConversationTree(
    conversationId: Args<"get_conversation_tree">["conversationId"],
  ): Promise<ConversationTreeView> {
    const view: ConversationTreeView = await callCommand({
      cmd: "get_conversation_tree",
      args: { conversationId },
    });
    // Every complete tree read passes here, so slide drafts of messages the tree no longer has
    // (turns dropped by a checkpoint rollback) are removed with them (CREAO-05).
    keepSlideDraftsOfMessages(view.conversation.id, Object.keys(view.nodes));
    return view;
  },

  async saveConversationDraft(params: Args<"save_conversation_draft">, options?: CommandOptions): Promise<StoredChatDraft> {
    return callCommand({ cmd: "save_conversation_draft", args: params }, options);
  },

  async switchBranch(params: Args<"switch_branch">): Promise<ConversationTreeView> {
    return callCommand({
      cmd: "switch_branch",
      args: params,
    });
  },

  async forkConversation(params: Args<"fork_conversation">): Promise<Conversation> {
    return callCommand({
      cmd: "fork_conversation",
      args: params,
    });
  },

  async setMessageMuted(params: Args<"set_message_muted">): Promise<TokenBudget> {
    return callCommand({
      cmd: "set_message_muted",
      args: params,
    });
  },

  async getTokenBudget(
    conversationId: Args<"get_token_budget">["conversationId"],
  ): Promise<TokenBudget> {
    return callCommand({
      cmd: "get_token_budget",
      args: { conversationId },
    });
  },

  async listCompactionSegments(
    conversationId: Args<"list_compaction_segments">["conversationId"],
  ): Promise<CompactionSegment[]> {
    return callCommand({
      cmd: "list_compaction_segments",
      args: { conversationId },
    });
  },

  async restoreCompactedSegment(
    params: Args<"restore_compacted_segment">,
  ): Promise<ConversationTreeView> {
    return callCommand({
      cmd: "restore_compacted_segment",
      args: params,
    });
  },

  async fetchStoredOutput(
    refId: Args<"fetch_stored_output">["refId"],
    conversationId?: Args<"fetch_stored_output">["conversationId"],
  ): Promise<StoredOutput> {
    return callCommand({
      cmd: "fetch_stored_output",
      args: { refId, conversationId: conversationId ?? null },
    });
  },

  async enhancePrompt(
    params: CommandParams<"enhance_prompt", "skillId" | "modelId">,
  ): Promise<PromptEnhanceResult> {
    return callCommand({
      cmd: "enhance_prompt",
      args: {
        rawPrompt: params.rawPrompt,
        skillId: params.skillId ?? null,
        modelId: params.modelId ?? null,
      },
    });
  },

  async sendMessage(req: Args<"send_message">["req"]): Promise<RunStartedResponse> {
    return callCommand({
      cmd: "send_message",
      args: { req },
    });
  },

  async retryMessageWithModel(
    req: Args<"retry_message_with_model">["req"],
  ): Promise<RunStartedResponse> {
    return callCommand({
      cmd: "retry_message_with_model",
      args: { req },
    });
  },

  async cancelRun(runId: Args<"cancel_run">["runId"]): Promise<boolean> {
    return callCommand({
      cmd: "cancel_run",
      args: { runId },
    });
  },

  async listBrowserSpaces(): Promise<BrowserSpaceState[]> {
    return callCommand({ cmd: "list_browser_spaces" });
  },

  async allocateBrowserSpace(
    conversationId: Args<"allocate_browser_space">["conversationId"] = null,
    profileId: Args<"allocate_browser_space">["profileId"] = null,
  ): Promise<BrowserSpaceState> {
    return callCommand({
      cmd: "allocate_browser_space",
      args: { conversationId, profileId },
    });
  },

  async releaseBrowserSpace(spaceId: Args<"release_browser_space">["spaceId"]): Promise<boolean> {
    return callCommand({
      cmd: "release_browser_space",
      args: { spaceId },
    });
  },

  async pickBrowserElement(
    spaceId: Args<"pick_browser_element">["spaceId"],
  ): Promise<PickedBrowserElement> {
    const picked = await callCommand({
      cmd: "pick_browser_element",
      args: { spaceId },
    });
    return readPickedBrowserElement(picked);
  },

  async executeBrowserScript(
    req: Args<"execute_browser_script">["req"],
  ): Promise<BrowserExecResult> {
    return callCommand({
      cmd: "execute_browser_script",
      args: { req },
    });
  },

  async resolveAsk(params: CommandParams<"resolve_ask", "note" | "decision">): Promise<boolean> {
    return callCommand({
      cmd: "resolve_ask",
      args: {
        requestId: params.requestId,
        approved: params.approved,
        note: params.note ?? null,
        decision: params.decision ?? null,
      },
    });
  },

  async listPendingAsks(): Promise<AskRequest[]> {
    return callCommand({ cmd: "list_pending_asks" });
  },

  async listSshConfigAliases(): Promise<SshConfigAlias[]> {
    return callCommand({ cmd: "list_ssh_config_aliases" });
  },

  async listSshProfiles(): Promise<SshHostSummary[]> {
    return callCommand({ cmd: "list_ssh_profiles" });
  },

  async saveSshProfile(profile: Args<"save_ssh_profile">["profile"]): Promise<SshHostSummary> {
    return callCommand({
      cmd: "save_ssh_profile",
      args: { profile },
    });
  },

  async deleteSshProfile(profileId: Args<"delete_ssh_profile">["profileId"]): Promise<boolean> {
    return callCommand({
      cmd: "delete_ssh_profile",
      args: { profileId },
    });
  },

  async connectSshProfile(params: Args<"connect_ssh_profile">): Promise<SshHostSummary> {
    return callCommand({
      cmd: "connect_ssh_profile",
      args: params,
    });
  },

  async disconnectSshProfile(
    profileId: Args<"disconnect_ssh_profile">["profileId"],
  ): Promise<SshHostSummary> {
    return callCommand({
      cmd: "disconnect_ssh_profile",
      args: { profileId },
    });
  },
  async addSshPortForward(params: Args<"add_ssh_port_forward">): Promise<SshHostSummary> {
    return callCommand({
      cmd: "add_ssh_port_forward",
      args: {
        profileId: params.profileId,
        localPort: params.localPort,
        remotePort: params.remotePort,
      },
    });
  },
  async cancelSshPortForward(params: Args<"cancel_ssh_port_forward">): Promise<SshHostSummary> {
    return callCommand({
      cmd: "cancel_ssh_port_forward",
      args: {
        profileId: params.profileId,
        localPort: params.localPort,
        remotePort: params.remotePort,
      },
    });
  },

  async executeSshCommand(req: Args<"execute_ssh_command">["req"]): Promise<SshExecResult> {
    return callCommand({
      cmd: "execute_ssh_command",
      args: { req },
    });
  },

  async bindConversationSsh(params: Args<"bind_conversation_ssh">): Promise<Conversation> {
    return callCommand({ cmd: "bind_conversation_ssh", args: params });
  },
  async setSshRemoteDir(params: Args<"set_ssh_remote_dir">): Promise<SshHostSummary> {
    return callCommand({ cmd: "set_ssh_remote_dir", args: params });
  },

  async listSshRemoteDir(params: Args<"list_ssh_remote_dir">): Promise<SshRemoteListing> {
    return callCommand({ cmd: "list_ssh_remote_dir", args: params });
  },

  async readSshRemoteFile(params: Args<"read_ssh_remote_file">): Promise<SshRemoteFile> {
    return callCommand({ cmd: "read_ssh_remote_file", args: params });
  },

  async getRunTrace(params?: Partial<Args<"get_run_trace">>): Promise<RunTraceEvent[]> {
    return callCommand({
      cmd: "get_run_trace",
      args: {
        runId: params?.runId ?? null,
        conversationId: params?.conversationId ?? null,
        limit: params?.limit ?? null,
      },
    });
  },

  async reportClientLog(entry: Args<"report_client_log">["entry"]): Promise<boolean> {
    return callCommand({
      cmd: "report_client_log",
      args: { entry },
    });
  },

  async listPalaces(): Promise<PalaceConfig[]> {
    return callCommand({ cmd: "list_palaces" });
  },

  async savePalace(palace: Args<"save_palace">["palace"]): Promise<PalaceConfig> {
    return callCommand({ cmd: "save_palace", args: { palace } });
  },

  async deletePalace(palaceId: Args<"delete_palace">["palaceId"]): Promise<boolean> {
    return callCommand({ cmd: "delete_palace", args: { palaceId } });
  },

  async mountPalaces(params: Args<"mount_palaces">): Promise<ConversationPalaceMount[]> {
    return callCommand({
      cmd: "mount_palaces",
      args: params,
    });
  },

  async listMountedPalaces(
    conversationId: Args<"list_mounted_palaces">["conversationId"],
  ): Promise<ConversationPalaceMount[]> {
    return callCommand({
      cmd: "list_mounted_palaces",
      args: { conversationId },
    });
  },

  async listMemories(
    params: CommandParams<"list_memories", "room" | "query" | "limit">,
  ): Promise<MemoryEntry[]> {
    return callCommand({
      cmd: "list_memories",
      args: {
        palaceId: params.palaceId,
        room: params.room ?? null,
        query: params.query ?? null,
        limit: params.limit ?? null,
      },
    });
  },

  async rememberEntry(params: CommandParams<
    "remember_entry",
    "conversationId" | "messageId" | "source"
  >): Promise<MemoryEntry> {
    return callCommand({
      cmd: "remember_entry",
      args: {
        palaceId: params.palaceId,
        room: params.room,
        content: params.content,
        conversationId: params.conversationId ?? null,
        messageId: params.messageId ?? null,
        source: params.source ?? "explicit_user",
      },
    });
  },

  async deleteMemory(params: Args<"delete_memory">): Promise<boolean> {
    return callCommand({ cmd: "delete_memory", args: params });
  },

  async exportPalace(palaceId: Args<"export_palace">["palaceId"]): Promise<MemoryEntry[]> {
    return callCommand({
      cmd: "export_palace",
      args: { palaceId },
    });
  },

  async importPalace(params: Args<"import_palace">): Promise<number> {
    return callCommand({ cmd: "import_palace", args: params });
  },

  async rebuildPalaceIndex(palaceId: Args<"rebuild_palace_index">["palaceId"]): Promise<number> {
    return callCommand({
      cmd: "rebuild_palace_index",
      args: { palaceId },
    });
  },

  async listBrowserProfiles(): Promise<BrowserProfileInfo[]> {
    return callCommand({ cmd: "list_browser_profiles" });
  },

  async cancelBrowserExec(spaceId: Args<"cancel_browser_exec">["spaceId"]): Promise<boolean> {
    return callCommand({
      cmd: "cancel_browser_exec",
      args: { spaceId },
    });
  },

  async listSitePermissions(
    conversationId: Args<"list_site_permissions">["conversationId"],
  ): Promise<SitePermission[]> {
    return callCommand({
      cmd: "list_site_permissions",
      args: { conversationId },
    });
  },

  async revokeSitePermission(params: Args<"revoke_site_permission">): Promise<boolean> {
    return callCommand({
      cmd: "revoke_site_permission",
      args: params,
    });
  },

  // MCP Plugins (6.9), Rules/Roles (6.10), Diagnose (7.6)
  async listPlugins(): Promise<ListedPlugin[]> {
    return callCommand({ cmd: "list_plugins" });
  },

  async registerPluginManifest(
    manifest: Args<"register_plugin_manifest">["manifest"],
  ): Promise<PluginRecord> {
    return callCommand({
      cmd: "register_plugin_manifest",
      args: { manifest },
    });
  },

  async approvePluginStart(
    pluginId: Args<"approve_plugin_start">["pluginId"],
  ): Promise<PluginRecord> {
    return callCommand({
      cmd: "approve_plugin_start",
      args: { pluginId },
    });
  },

  async enablePluginTools(
    pluginId: Args<"enable_plugin_tools">["pluginId"],
  ): Promise<PluginRecord> {
    return callCommand({
      cmd: "enable_plugin_tools",
      args: { pluginId },
    });
  },

  async disablePlugin(pluginId: Args<"disable_plugin">["pluginId"]): Promise<PluginRecord> {
    return callCommand({
      cmd: "disable_plugin",
      args: { pluginId },
    });
  },

  async deletePlugin(pluginId: Args<"delete_plugin">["pluginId"]): Promise<boolean> {
    return callCommand({
      cmd: "delete_plugin",
      args: { pluginId },
    });
  },

  async setPluginToolAutoApprove(
    params: Args<"set_plugin_tool_auto_approve">,
  ): Promise<PluginRecord> {
    return callCommand({
      cmd: "set_plugin_tool_auto_approve",
      args: params,
    });
  },

  async listGuardRules(): Promise<GuardRulesSnapshot> {
    return callCommand({ cmd: "list_guard_rules" });
  },

  async saveUserGuardRule(rule: Args<"save_user_guard_rule">["rule"]): Promise<UserGuardRule> {
    return callCommand({
      cmd: "save_user_guard_rule",
      args: { rule },
    });
  },

  async deleteUserGuardRule(ruleId: Args<"delete_user_guard_rule">["ruleId"]): Promise<boolean> {
    return callCommand({
      cmd: "delete_user_guard_rule",
      args: { ruleId },
    });
  },

  async saveRuleException(
    exception: Args<"save_rule_exception">["exception"],
  ): Promise<GuardRuleException> {
    return callCommand({
      cmd: "save_rule_exception",
      args: { exception },
    });
  },

  async deleteRuleException(
    exceptionId: Args<"delete_rule_exception">["exceptionId"],
  ): Promise<boolean> {
    return callCommand({
      cmd: "delete_rule_exception",
      args: { exceptionId },
    });
  },

  async resetGuardRules(): Promise<GuardRulesSnapshot> {
    return callCommand({ cmd: "reset_guard_rules" });
  },

  async listAgentRoles(): Promise<AgentRoleInfo[]> {
    return callCommand({ cmd: "list_agent_roles" });
  },

  async saveCustomRole(role: Args<"save_custom_role">["role"]): Promise<CustomRoleConfig> {
    return callCommand({
      cmd: "save_custom_role",
      args: { role },
    });
  },

  async deleteCustomRole(roleId: Args<"delete_custom_role">["roleId"]): Promise<boolean> {
    return callCommand({
      cmd: "delete_custom_role",
      args: { roleId },
    });
  },

  async runDiagnose(): Promise<DiagnoseReport> {
    return callCommand({ cmd: "run_diagnose" });
  },

  /** INFRA-07b: steps of this server's startup worktree cleanup that failed. */
  async listStartupCleanupFailures(): Promise<StartupCleanupFailure[]> {
    return callCommand({ cmd: "list_startup_cleanup_failures" });
  },

  ...createAccountTransport(callCommand),
  ...createDiagnosticsTransport(callCommand),
  ...createQueueTransport(callCommand),
  ...createGroupTransport(callCommand),
  ...createStudioTransport(callCommand),
  ...createSkillsTransport(callCommand),
  ...createTasksTransport(callCommand),
  ...createWorkspaceTransport(callCommand),
  ...createComputerTransport(callCommand),

  /** LAN-HARDEN-01: whether the server reports this Web shell as reachable from the local
   * network. The desktop window is never served over the network. */
  async webShellLanMode(): Promise<boolean> {
    if (isTauriRuntime()) return false;
    return httpClient.lanMode();
  },

  async replayEvents(params: {
    runId?: string;
    sinceSeq?: number;
    sinceId?: number;
  }) {
    if (isTauriRuntime()) {
      return { events: [], resyncRequired: true, headStreamId: 0 };
    }
    return httpClient.replayEvents(params);
  },

  async listen<K extends HarnessEventName>(
    event: K,
    handler: (payload: HarnessEventPayload<K>) => void,
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return tauriListen<HarnessEventPayload<K>>(event, (ev) =>
        handler(ev.payload),
      );
    }
    return httpClient.listen(event, handler);
  },
};

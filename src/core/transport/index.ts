import { invoke } from "@tauri-apps/api/core";
import { listen as tauriListen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AgentRoleInfo,
  AskDecision,
  AskRequest,
  BrowserExecRequest,
  BrowserExecResult,
  BrowserProfileInfo,
  BrowserSpaceState,
  CapabilityKind,
  ClientLogEntry,
  Command,
  CompactionSegment,
  Conversation,
  ConversationCapability,
  ConversationPalaceMount,
  ConversationTreeView,
  CustomRoleConfig,
  DiagnoseReport,
  GlobalConfig,
  GuardRuleException,
  GuardRulesSnapshot,
  MemoryEntry,
  MemorySource,
  ModelSpec,
  StoredOutput,
  PalaceConfig,
  PluginManifest,
  PluginRecord,
  PromptEnhanceResult,
  RetryMessageRequest,
  RunStartedResponse,
  RunTraceEvent,
  Skill,
  SendMessageRequest,
  SitePermission,
  SshConfigAlias,
  SshExecRequest,
  SshExecResult,
  SshHostConfig,
  SshHostSummary,
  TokenBudget,
  UserGuardRule,
} from "@/core/bindings";
import {
  createHttpShellClient,
  type HarnessEventName,
  type HarnessEventPayload,
} from "@/core/transport/httpShell";
import { createDiagnosticsTransport } from "@/core/transport/diagnosticsCommands";
import { createQueueTransport } from "@/core/transport/queueCommands";
import { createSkillsTransport } from "@/core/transport/skillsCommands";
import { createTasksTransport } from "@/core/transport/tasksCommands";
import { createWorkspaceTransport } from "@/core/transport/workspaceCommands";

export type { HarnessEventName, HarnessEventPayload };

export interface GatewayTestResult {
  ok: boolean;
  latencyMs: number;
  modelCount: number;
  models: ModelSpec[];
  error?: string;
}

export interface PickedBrowserElement {
  cancelled: boolean;
  selector?: string;
  tag?: string;
  attributes?: Record<string, string>;
  outerHtml?: string;
  computedStyles?: Record<string, string>;
  rect?: { x: number; y: number; width: number; height: number } | null;
  url?: string;
  title?: string;
  screenshotBase64?: string | null;
  untrustedQuote?: string;
}

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    ("__TAURI_INTERNALS__" in window || "__TAURI__" in window)
  );
}

export function isLocalGatewayUrl(baseUrl: string): boolean {
  try {
    const u = new URL(baseUrl.trim());
    return (
      u.hostname === "localhost" ||
      u.hostname === "127.0.0.1" ||
      u.hostname === "::1" ||
      u.hostname === "[::1]"
    );
  } catch {
    return false;
  }
}

/**
 * Single shared gateway-configuration check (M12 #6 / U-01).
 * Loopback gateways (Ollama, LM Studio, etc.) do not require an API key;
 * remote gateways require either a saved keychain key (`hasApiKey`) or inline `apiKey`.
 */
export function isGatewayConfigured(
  config: Pick<GlobalConfig, "gatewayBaseUrl" | "apiKey" | "hasApiKey"> | null,
): boolean {
  if (!config) return false;
  const baseUrl = config.gatewayBaseUrl.trim();
  if (!baseUrl) return false;
  if (isLocalGatewayUrl(baseUrl)) return true;
  return Boolean(config.hasApiKey || config.apiKey.trim());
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

async function callCommand<T>(
  command: Command,
  tauriArgs?: Record<string, unknown>,
): Promise<T> {
  if (isTauriRuntime()) {
    const args =
      tauriArgs ?? ("args" in command ? (command.args as Record<string, unknown>) : undefined);
    return args !== undefined
      ? invoke<T>(command.cmd, args)
      : invoke<T>(command.cmd);
  }
  return httpClient.sendCommand<T>(command);
}

export const ipc = {
  async getConfig(): Promise<GlobalConfig> {
    return callCommand<GlobalConfig>({ cmd: "get_config" });
  },

  async saveConfig(config: GlobalConfig): Promise<GlobalConfig> {
    return callCommand<GlobalConfig>({ cmd: "save_config", args: { config } });
  },

  async listModels(): Promise<ModelSpec[]> {
    return callCommand<ModelSpec[]>({ cmd: "list_models" });
  },

  async syncGatewayModels(): Promise<ModelSpec[]> {
    return callCommand<ModelSpec[]>({ cmd: "sync_gateway_models" });
  },

  async testGatewayConnection(
    overrideConfig?: Partial<GlobalConfig>,
  ): Promise<GatewayTestResult> {
    const start = Date.now();
    try {
      let models: ModelSpec[];
      if (overrideConfig) {
        const baseCfg = await ipc.getConfig();
        const draft: GlobalConfig = { ...baseCfg, ...overrideConfig };
        models = await callCommand<ModelSpec[]>({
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
        error: err instanceof Error ? err.message : String(err),
      };
    }
  },

  async listSkills(): Promise<Skill[]> {
    return callCommand<Skill[]>({ cmd: "list_skills" });
  },

  async listConversations(query: string | null = null): Promise<Conversation[]> {
    return callCommand<Conversation[]>({
      cmd: "list_conversations",
      args: { query },
    });
  },

  async createConversation(params: {
    title?: string | null;
    model?: string | null;
    skillId?: string | null;
  }): Promise<Conversation> {
    const title = params.title ?? null;
    const model = params.model ?? null;
    const skillId = params.skillId ?? null;
    // Desktop Tauri bridge takes `model`, while unified HTTP Command expects `activeModel`.
    return callCommand<Conversation>(
      {
        cmd: "create_conversation",
        args: { title, activeModel: model, skillId },
      },
      { title, model, skillId },
    );
  },

  async renameConversation(
    conversationId: string,
    title: string,
  ): Promise<Conversation | null> {
    const clean = title.trim();
    if (!clean) return null;
    return callCommand<Conversation>({
      cmd: "rename_conversation",
      args: { conversationId, title: clean },
    });
  },

  async deleteConversation(conversationId: string): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "delete_conversation",
      args: { conversationId },
    });
  },

  async updateConversationSkill(params: {
    conversationId: string;
    skillId: string | null;
  }): Promise<Conversation> {
    return callCommand<Conversation>({
      cmd: "update_conversation_skill",
      args: params,
    });
  },

  async updateConversationModel(
    conversationId: string,
    model: string,
  ): Promise<Conversation | null> {
    const clean = model.trim();
    if (!clean) return null;
    return callCommand<Conversation>({
      cmd: "update_conversation_model",
      args: { conversationId, model: clean },
    });
  },

  async compactConversation(
    conversationId: string,
  ): Promise<ConversationTreeView> {
    return callCommand<ConversationTreeView>({
      cmd: "compact_conversation",
      args: { conversationId },
    });
  },

  async getConversationTree(
    conversationId: string,
  ): Promise<ConversationTreeView> {
    return callCommand<ConversationTreeView>({
      cmd: "get_conversation_tree",
      args: { conversationId },
    });
  },

  async switchBranch(params: {
    conversationId: string;
    parentId: string;
    childId: string;
  }): Promise<ConversationTreeView> {
    return callCommand<ConversationTreeView>({
      cmd: "switch_branch",
      args: params,
    });
  },

  async forkConversation(params: {
    conversationId: string;
    fromMessageId: string;
  }): Promise<Conversation> {
    return callCommand<Conversation>({
      cmd: "fork_conversation",
      args: params,
    });
  },

  async setMessageMuted(params: {
    conversationId: string;
    messageId: string;
    muted: boolean;
  }): Promise<TokenBudget> {
    return callCommand<TokenBudget>({
      cmd: "set_message_muted",
      args: params,
    });
  },

  async getTokenBudget(conversationId: string): Promise<TokenBudget> {
    return callCommand<TokenBudget>({
      cmd: "get_token_budget",
      args: { conversationId },
    });
  },

  async listCompactionSegments(
    conversationId: string,
  ): Promise<CompactionSegment[]> {
    return callCommand<CompactionSegment[]>({
      cmd: "list_compaction_segments",
      args: { conversationId },
    });
  },

  async restoreCompactedSegment(params: {
    conversationId: string;
    segmentId: string;
  }): Promise<ConversationTreeView> {
    return callCommand<ConversationTreeView>({
      cmd: "restore_compacted_segment",
      args: params,
    });
  },

  async fetchStoredOutput(
    refId: string,
    conversationId?: string | null,
  ): Promise<StoredOutput> {
    return callCommand<StoredOutput>({
      cmd: "fetch_stored_output",
      args: { refId, conversationId: conversationId ?? null },
    });
  },

  async enhancePrompt(params: {
    rawPrompt: string;
    skillId?: string | null;
    modelId?: string | null;
  }): Promise<PromptEnhanceResult> {
    return callCommand<PromptEnhanceResult>({
      cmd: "enhance_prompt",
      args: {
        rawPrompt: params.rawPrompt,
        skillId: params.skillId ?? null,
        modelId: params.modelId ?? null,
      },
    });
  },

  async sendMessage(req: SendMessageRequest): Promise<RunStartedResponse> {
    return callCommand<RunStartedResponse>({
      cmd: "send_message",
      args: { req },
    });
  },

  async retryMessageWithModel(
    req: RetryMessageRequest,
  ): Promise<RunStartedResponse> {
    return callCommand<RunStartedResponse>({
      cmd: "retry_message_with_model",
      args: { req },
    });
  },

  async cancelRun(runId: string): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "cancel_run",
      args: { runId },
    });
  },

  async listBrowserSpaces(): Promise<BrowserSpaceState[]> {
    return callCommand<BrowserSpaceState[]>({ cmd: "list_browser_spaces" });
  },

  async allocateBrowserSpace(
    conversationId: string | null = null,
    profileId: string | null = null,
  ): Promise<BrowserSpaceState> {
    return callCommand<BrowserSpaceState>({
      cmd: "allocate_browser_space",
      args: { conversationId, profileId },
    });
  },

  async releaseBrowserSpace(spaceId: string): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "release_browser_space",
      args: { spaceId },
    });
  },

  async pickBrowserElement(spaceId: string): Promise<PickedBrowserElement> {
    return callCommand<PickedBrowserElement>({
      cmd: "pick_browser_element",
      args: { spaceId },
    });
  },

  async executeBrowserScript(
    req: BrowserExecRequest,
  ): Promise<BrowserExecResult> {
    return callCommand<BrowserExecResult>({
      cmd: "execute_browser_script",
      args: { req },
    });
  },

  async resolveAsk(params: {
    requestId: string;
    approved: boolean;
    note?: string | null;
    decision?: AskDecision | null;
  }): Promise<boolean> {
    return callCommand<boolean>({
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
    return callCommand<AskRequest[]>({ cmd: "list_pending_asks" });
  },

  async listSshConfigAliases(): Promise<SshConfigAlias[]> {
    return callCommand<SshConfigAlias[]>({ cmd: "list_ssh_config_aliases" });
  },

  async listSshProfiles(): Promise<SshHostSummary[]> {
    return callCommand<SshHostSummary[]>({ cmd: "list_ssh_profiles" });
  },

  async saveSshProfile(profile: SshHostConfig): Promise<SshHostSummary> {
    return callCommand<SshHostSummary>({
      cmd: "save_ssh_profile",
      args: { profile },
    });
  },

  async deleteSshProfile(profileId: string): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "delete_ssh_profile",
      args: { profileId },
    });
  },

  async connectSshProfile(params: {
    profileId: string;
    readOnlyMode: boolean;
  }): Promise<SshHostSummary> {
    return callCommand<SshHostSummary>({
      cmd: "connect_ssh_profile",
      args: params,
    });
  },

  async disconnectSshProfile(profileId: string): Promise<SshHostSummary> {
    return callCommand<SshHostSummary>({
      cmd: "disconnect_ssh_profile",
      args: { profileId },
    });
  },
  async addSshPortForward(params: {
    profileId: string;
    localPort: number;
    remotePort: number;
  }): Promise<SshHostSummary> {
    return callCommand<SshHostSummary>({
      cmd: "add_ssh_port_forward",
      args: {
        profileId: params.profileId,
        localPort: params.localPort,
        remotePort: params.remotePort,
      },
    });
  },
  async cancelSshPortForward(params: {
    profileId: string;
    localPort: number;
    remotePort: number;
  }): Promise<SshHostSummary> {
    return callCommand<SshHostSummary>({
      cmd: "cancel_ssh_port_forward",
      args: {
        profileId: params.profileId,
        localPort: params.localPort,
        remotePort: params.remotePort,
      },
    });
  },

  async executeSshCommand(req: SshExecRequest): Promise<SshExecResult> {
    return callCommand<SshExecResult>({
      cmd: "execute_ssh_command",
      args: { req },
    });
  },

  async getRunTrace(params?: {
    runId?: string | null;
    conversationId?: string | null;
    limit?: number | null;
  }): Promise<RunTraceEvent[]> {
    return callCommand<RunTraceEvent[]>({
      cmd: "get_run_trace",
      args: {
        runId: params?.runId ?? null,
        conversationId: params?.conversationId ?? null,
        limit: params?.limit ?? null,
      },
    });
  },

  async reportClientLog(entry: ClientLogEntry): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "report_client_log",
      args: { entry },
    });
  },

  async listPalaces(): Promise<PalaceConfig[]> {
    return callCommand<PalaceConfig[]>({ cmd: "list_palaces" });
  },

  async savePalace(palace: PalaceConfig): Promise<PalaceConfig> {
    return callCommand<PalaceConfig>({ cmd: "save_palace", args: { palace } });
  },

  async deletePalace(palaceId: string): Promise<boolean> {
    return callCommand<boolean>({ cmd: "delete_palace", args: { palaceId } });
  },

  async mountPalaces(params: {
    conversationId: string;
    palaceIds: string[];
  }): Promise<ConversationPalaceMount[]> {
    return callCommand<ConversationPalaceMount[]>({
      cmd: "mount_palaces",
      args: params,
    });
  },

  async listMountedPalaces(
    conversationId: string,
  ): Promise<ConversationPalaceMount[]> {
    return callCommand<ConversationPalaceMount[]>({
      cmd: "list_mounted_palaces",
      args: { conversationId },
    });
  },

  async listMemories(params: {
    palaceId: string;
    room?: string | null;
    query?: string | null;
    limit?: number | null;
  }): Promise<MemoryEntry[]> {
    return callCommand<MemoryEntry[]>({
      cmd: "list_memories",
      args: {
        palaceId: params.palaceId,
        room: params.room ?? null,
        query: params.query ?? null,
        limit: params.limit ?? null,
      },
    });
  },

  async rememberEntry(params: {
    palaceId: string;
    room: string;
    content: string;
    conversationId?: string | null;
    messageId?: string | null;
    source?: MemorySource;
  }): Promise<MemoryEntry> {
    return callCommand<MemoryEntry>({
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

  async deleteMemory(params: {
    palaceId: string;
    entryId: string;
  }): Promise<boolean> {
    return callCommand<boolean>({ cmd: "delete_memory", args: params });
  },

  async exportPalace(palaceId: string): Promise<MemoryEntry[]> {
    return callCommand<MemoryEntry[]>({
      cmd: "export_palace",
      args: { palaceId },
    });
  },

  async importPalace(params: {
    palaceId: string;
    entries: MemoryEntry[];
  }): Promise<number> {
    return callCommand<number>({ cmd: "import_palace", args: params });
  },

  async rebuildPalaceIndex(palaceId: string): Promise<number> {
    return callCommand<number>({
      cmd: "rebuild_palace_index",
      args: { palaceId },
    });
  },

  async listBrowserProfiles(): Promise<BrowserProfileInfo[]> {
    return callCommand<BrowserProfileInfo[]>({ cmd: "list_browser_profiles" });
  },

  async cancelBrowserExec(spaceId: string): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "cancel_browser_exec",
      args: { spaceId },
    });
  },

  async listSitePermissions(conversationId: string): Promise<SitePermission[]> {
    return callCommand<SitePermission[]>({
      cmd: "list_site_permissions",
      args: { conversationId },
    });
  },

  async revokeSitePermission(params: {
    conversationId: string;
    origin: string;
  }): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "revoke_site_permission",
      args: params,
    });
  },

  async listConversationCapabilities(
    conversationId: string,
  ): Promise<ConversationCapability[]> {
    return callCommand<ConversationCapability[]>({
      cmd: "list_conversation_capabilities",
      args: { conversationId },
    });
  },

  async revokeConversationCapability(params: {
    conversationId: string;
    capability: CapabilityKind;
  }): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "revoke_conversation_capability",
      args: params,
    });
  },

  // MCP Plugins (6.9), Rules/Roles (6.10), Diagnose (7.6)
  async listPlugins(): Promise<PluginRecord[]> {
    return callCommand<PluginRecord[]>({ cmd: "list_plugins" });
  },

  async registerPluginManifest(manifest: PluginManifest): Promise<PluginRecord> {
    return callCommand<PluginRecord>({
      cmd: "register_plugin_manifest",
      args: { manifest },
    });
  },

  async approvePluginStart(pluginId: string): Promise<PluginRecord> {
    return callCommand<PluginRecord>({
      cmd: "approve_plugin_start",
      args: { pluginId },
    });
  },

  async enablePluginTools(pluginId: string): Promise<PluginRecord> {
    return callCommand<PluginRecord>({
      cmd: "enable_plugin_tools",
      args: { pluginId },
    });
  },

  async disablePlugin(pluginId: string): Promise<PluginRecord> {
    return callCommand<PluginRecord>({
      cmd: "disable_plugin",
      args: { pluginId },
    });
  },

  async deletePlugin(pluginId: string): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "delete_plugin",
      args: { pluginId },
    });
  },

  async setPluginToolAutoApprove(params: {
    pluginId: string;
    toolName: string;
    autoApprove: boolean;
  }): Promise<PluginRecord> {
    return callCommand<PluginRecord>({
      cmd: "set_plugin_tool_auto_approve",
      args: params,
    });
  },

  async listGuardRules(): Promise<GuardRulesSnapshot> {
    return callCommand<GuardRulesSnapshot>({ cmd: "list_guard_rules" });
  },

  async saveUserGuardRule(rule: UserGuardRule): Promise<UserGuardRule> {
    return callCommand<UserGuardRule>({
      cmd: "save_user_guard_rule",
      args: { rule },
    });
  },

  async deleteUserGuardRule(ruleId: string): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "delete_user_guard_rule",
      args: { ruleId },
    });
  },

  async saveRuleException(
    exception: GuardRuleException,
  ): Promise<GuardRuleException> {
    return callCommand<GuardRuleException>({
      cmd: "save_rule_exception",
      args: { exception },
    });
  },

  async deleteRuleException(exceptionId: string): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "delete_rule_exception",
      args: { exceptionId },
    });
  },

  async resetGuardRules(): Promise<GuardRulesSnapshot> {
    return callCommand<GuardRulesSnapshot>({ cmd: "reset_guard_rules" });
  },

  async listAgentRoles(): Promise<AgentRoleInfo[]> {
    return callCommand<AgentRoleInfo[]>({ cmd: "list_agent_roles" });
  },

  async saveCustomRole(role: CustomRoleConfig): Promise<CustomRoleConfig> {
    return callCommand<CustomRoleConfig>({
      cmd: "save_custom_role",
      args: { role },
    });
  },

  async deleteCustomRole(roleId: string): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "delete_custom_role",
      args: { roleId },
    });
  },

  async runDiagnose(): Promise<DiagnoseReport> {
    return callCommand<DiagnoseReport>({ cmd: "run_diagnose" });
  },

  ...createDiagnosticsTransport(callCommand),
  ...createQueueTransport(callCommand),
  ...createSkillsTransport(callCommand),
  ...createTasksTransport(callCommand),
  ...createWorkspaceTransport(callCommand),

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

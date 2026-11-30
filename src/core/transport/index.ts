import { invoke } from "@tauri-apps/api/core";
import { listen as tauriListen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  ApprovalDecision,
  ApprovalRequest,
  BrowserExecRequest,
  BrowserExecResult,
  BrowserSpaceState,
  ClientLogEntry,
  Command,
  CompactionSegment,
  Conversation,
  ConversationTreeView,
  EnhancePromptResponse,
  GlobalConfig,
  ModelSpec,
  OffloadedRef,
  RetryMessageRequest,
  RunStartedResponse,
  RunTraceEvent,
  ScenarioPreset,
  SendMessageRequest,
  SshConfigAlias,
  SshExecRequest,
  SshExecResult,
  SshHostConfig,
  SshHostSummary,
  TokenBudget,
} from "@/core/bindings";
import {
  createHttpShellClient,
  type HarnessEventName,
  type HarnessEventPayload,
} from "@/core/transport/httpShell";

export type { HarnessEventName, HarnessEventPayload };

export interface GatewayTestResult {
  ok: boolean;
  latencyMs: number;
  modelCount: number;
  models: ModelSpec[];
  error?: string;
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

  async listPresets(): Promise<ScenarioPreset[]> {
    return callCommand<ScenarioPreset[]>({ cmd: "list_presets" });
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
    presetId?: string | null;
  }): Promise<Conversation> {
    const title = params.title ?? null;
    const model = params.model ?? null;
    const presetId = params.presetId ?? null;
    // Desktop Tauri bridge takes `model`, while unified HTTP Command expects `activeModel`.
    return callCommand<Conversation>(
      {
        cmd: "create_conversation",
        args: { title, activeModel: model, presetId },
      },
      { title, model, presetId },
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

  async updateConversationPreset(params: {
    conversationId: string;
    presetId: string | null;
  }): Promise<Conversation> {
    return callCommand<Conversation>({
      cmd: "update_conversation_preset",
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

  async fetchOffloadedRef(refId: string): Promise<OffloadedRef> {
    return callCommand<OffloadedRef>({
      cmd: "fetch_offloaded_ref",
      args: { refId },
    });
  },

  async enhancePrompt(params: {
    rawPrompt: string;
    presetId?: string | null;
    modelId?: string | null;
  }): Promise<EnhancePromptResponse> {
    return callCommand<EnhancePromptResponse>({
      cmd: "enhance_prompt",
      args: {
        rawPrompt: params.rawPrompt,
        presetId: params.presetId ?? null,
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
  ): Promise<BrowserSpaceState> {
    return callCommand<BrowserSpaceState>({
      cmd: "allocate_browser_space",
      args: { conversationId },
    });
  },

  async releaseBrowserSpace(spaceId: string): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "release_browser_space",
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

  async resolveApproval(params: {
    requestId: string;
    approved: boolean;
    note?: string | null;
    decision?: ApprovalDecision | null;
  }): Promise<boolean> {
    return callCommand<boolean>({
      cmd: "resolve_approval",
      args: {
        requestId: params.requestId,
        approved: params.approved,
        note: params.note ?? null,
        decision: params.decision ?? null,
      },
    });
  },

  async listPendingApprovals(): Promise<ApprovalRequest[]> {
    return callCommand<ApprovalRequest[]>({ cmd: "list_pending_approvals" });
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

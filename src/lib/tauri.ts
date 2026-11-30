import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  ApprovalRequest,
  BrowserAction,
  BrowserExecResult,
  BrowserSpaceState,
  Conversation,
  ConversationTreeView,
  EnhancePromptResponse,
  ExecuteBrowserScriptRequest,
  GlobalConfig,
  HarnessDeltaEvent,
  HarnessDoneEvent,
  HarnessErrorEvent,
  HarnessPhaseEvent,
  HarnessReasoningEvent,
  HitlApprovalResolvedEvent,
  MessageNode,
  ModelSpec,
  OffloadedRef,
  RagDoc,
  RetryMessageRequest,
  RiskCategory,
  RunStartedResponse,
  ScenarioPreset,
  SendMessageRequest,
  SshExecRequest,
  SshExecResult,
  SshProfile,
  TokenBudget,
  TokenUsage,
} from "@/types/ipc";
import { estimateTokens } from "@/lib/utils";
import {
  buildSystemPrompt,
  enhancePromptViaGateway,
  fetchGatewayModels,
  isLocalGatewayUrl,
  streamGatewayChat,
  synthesizeModelSpec,
} from "@/lib/gateway";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export type WorkspaceEventMap = {
  "harness:phase": HarnessPhaseEvent;
  "harness:reasoning": HarnessReasoningEvent;
  "harness:delta": HarnessDeltaEvent;
  "harness:done": HarnessDoneEvent;
  "harness:error": HarnessErrorEvent;
  "hitl:approval_required": ApprovalRequest;
  "hitl:approval_resolved": HitlApprovalResolvedEvent;
  "browser:space_updated": BrowserSpaceState;
  "ssh:status_updated": SshProfile;
};

export type WorkspaceEventName = keyof WorkspaceEventMap;

export interface GatewayTestResult {
  ok: boolean;
  latencyMs: number;
  modelCount: number;
  models: ModelSpec[];
  error?: string;
}

// ---------------------------------------------------------------------------
// Web Runtime Adapter (Real Gateway via /api/gateway-proxy + localStorage)
// ---------------------------------------------------------------------------

type Listener<T> = (payload: T) => void;

class WebEventBus {
  private listeners = new Map<string, Set<Listener<unknown>>>();

  on<K extends WorkspaceEventName>(
    event: K,
    handler: Listener<WorkspaceEventMap[K]>,
  ): UnlistenFn {
    let set = this.listeners.get(event);
    if (!set) {
      set = new Set();
      this.listeners.set(event, set);
    }
    const wrapped = handler as Listener<unknown>;
    set.add(wrapped);
    return () => {
      set?.delete(wrapped);
    };
  }

  emit<K extends WorkspaceEventName>(
    event: K,
    payload: WorkspaceEventMap[K],
  ): void {
    const set = this.listeners.get(event);
    if (!set) return;
    set.forEach((fn) => fn(payload));
  }
}

const webBus = new WebEventBus();

const STORAGE_CONFIG_KEY = "prism-web-config-v2";
const STORAGE_STATE_KEY = "prism-web-workspace-v2";

const DEFAULT_MODELS: ModelSpec[] = [
  {
    id: "claude-sonnet-4",
    name: "Claude Sonnet 4",
    provider: "claude",
    tags: ["Reasoning", "Vision", "Tools", "Code"],
    billingMultiplier: 1.0,
    contextWindow: 200000,
    inputPricePer1k: 0.003,
    outputPricePer1k: 0.015,
  },
  {
    id: "gpt-4.1",
    name: "GPT-4.1",
    provider: "openai",
    tags: ["Vision", "Tools", "Fast"],
    billingMultiplier: 1.0,
    contextWindow: 1000000,
    inputPricePer1k: 0.002,
    outputPricePer1k: 0.008,
  },
  {
    id: "o3-mini",
    name: "o3-mini",
    provider: "openai",
    tags: ["Reasoning", "Fast"],
    billingMultiplier: 0.6,
    contextWindow: 200000,
    inputPricePer1k: 0.0011,
    outputPricePer1k: 0.0044,
  },
  {
    id: "deepseek-r1",
    name: "DeepSeek R1",
    provider: "openai",
    tags: ["Reasoning", "Code"],
    billingMultiplier: 0.3,
    contextWindow: 128000,
    inputPricePer1k: 0.00055,
    outputPricePer1k: 0.00219,
  },
  {
    id: "gemini-2.5-pro",
    name: "Gemini 2.5 Pro",
    provider: "openai",
    tags: ["Reasoning", "Vision", "Tools"],
    billingMultiplier: 1.2,
    contextWindow: 1000000,
    inputPricePer1k: 0.00125,
    outputPricePer1k: 0.01,
  },
];

const DEFAULT_PRESETS: ScenarioPreset[] = [
  {
    id: "interactive-studio",
    title: "3D & Web Studio",
    subtitle: "Interactive HTML, WebGL & React apps",
    icon: "sparkles",
    systemPrompt:
      "Produce complete, self-contained interactive HTML/WebGL/Three.js or React artifacts inside a single fenced code block. Ensure responsive canvas resizing (window resize listener), clean lighting, orbit/camera controls, and zero broken asset links.",
    enabledTools: ["artifact_preview"],
    defaultModel: "gpt-4.1",
  },
  {
    id: "code-review",
    title: "Code Review",
    subtitle: "Security, invariants & minimal diffs",
    icon: "code",
    systemPrompt:
      "Review code with strict focus on correctness, concurrency invariants, error handling, and minimal diffs.",
    enabledTools: ["code_analysis"],
    defaultModel: "claude-sonnet-4",
  },
  {
    id: "architecture-design",
    title: "Architecture Design",
    subtitle: "Trade-offs, boundaries & diagrams",
    icon: "layers",
    systemPrompt:
      "Design minimal, high-cohesion systems with explicit failure boundaries, data flow clarity, and clean interfaces.",
    enabledTools: ["artifact_preview"],
    defaultModel: "claude-sonnet-4",
  },
  {
    id: "browser-research",
    title: "Browser Research",
    subtitle: "ego lite multi-Space web extraction",
    icon: "globe",
    systemPrompt:
      "Use ego lite browser Spaces to gather concise semantic snapshots, cite URLs, and pause before risky actions.",
    enabledTools: ["ego_lite_browser"],
    defaultModel: "claude-sonnet-4",
  },
];

interface PersistedWebData {
  models: ModelSpec[];
  conversations: Conversation[];
  nodesByConv: Record<string, Record<string, MessageNode>>;
  spaces: BrowserSpaceState[];
  sshProfiles: SshProfile[];
}

interface ActiveWebRun {
  controller: AbortController;
  conversationId: string;
  messageId: string;
}

interface WebWorkspaceState extends PersistedWebData {
  config: GlobalConfig;
  offloadedRefs: Record<string, OffloadedRef>;
  pendingApprovals: Map<
    string,
    { req: ApprovalRequest; resolve: (approved: boolean) => void }
  >;
  activeRuns: Map<string, ActiveWebRun>;
}

function makeUuid(prefix: string): string {
  return `${prefix}-${Math.random().toString(36).slice(2, 10)}`;
}

function defaultWebConfig(): GlobalConfig {
  return {
    gatewayBaseUrl: "https://api.openai.com/v1",
    apiKey: "",
    globalUserRules: "",
    balanceUsd: 15.0,
    defaultModel: "gpt-4.1",
    maxSelfHealRetries: 2,
  };
}

function loadStoredConfig(): GlobalConfig {
  const fallback = defaultWebConfig();
  if (typeof window === "undefined") return fallback;
  try {
    const raw = localStorage.getItem(STORAGE_CONFIG_KEY);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw) as Partial<GlobalConfig>;
    return {
      gatewayBaseUrl:
        typeof parsed.gatewayBaseUrl === "string" && parsed.gatewayBaseUrl.trim()
          ? parsed.gatewayBaseUrl.trim()
          : fallback.gatewayBaseUrl,
      apiKey: typeof parsed.apiKey === "string" ? parsed.apiKey : "",
      globalUserRules:
        typeof parsed.globalUserRules === "string"
          ? parsed.globalUserRules
          : "",
      balanceUsd:
        typeof parsed.balanceUsd === "number" &&
        Number.isFinite(parsed.balanceUsd)
          ? parsed.balanceUsd
          : fallback.balanceUsd,
      defaultModel:
        typeof parsed.defaultModel === "string" && parsed.defaultModel.trim()
          ? parsed.defaultModel.trim()
          : fallback.defaultModel,
      maxSelfHealRetries:
        typeof parsed.maxSelfHealRetries === "number"
          ? Math.max(0, Math.min(5, Math.round(parsed.maxSelfHealRetries)))
          : fallback.maxSelfHealRetries,
    };
  } catch {
    return fallback;
  }
}

function saveStoredConfig(cfg: GlobalConfig): void {
  if (typeof window === "undefined") return;
  try {
    localStorage.setItem(STORAGE_CONFIG_KEY, JSON.stringify(cfg));
  } catch {
    // ignore storage quota errors
  }
}

function createFreshWorkspaceData(): PersistedWebData {
  const now = new Date().toISOString();
  const convId = "conv-welcome";
  return {
    models: structuredClone(DEFAULT_MODELS),
    conversations: [
      {
        id: convId,
        title: "New Chat",
        activeModel: "gpt-4.1",
        presetId: null,
        rootMessageId: null,
        rollingSummary: null,
        createdAt: now,
        updatedAt: now,
      },
    ],
    nodesByConv: {
      [convId]: {},
    },
    spaces: [
      {
        spaceId: "space-1",
        conversationId: convId,
        url: "https://docs.tauri.app/v2/",
        title: "ego lite Space #1",
        status: "idle",
        lastSnapshotSummary:
          "Ready for live web inspection. Enter a URL above and click Run.",
        screenshotBase64: null,
        updatedAt: now,
      },
    ],
    sshProfiles: [
      {
        id: "ssh-prod-app-01",
        label: "prod-app-01",
        host: "10.0.14.22",
        port: 22,
        username: "ops",
        identityFile: "~/.ssh/id_ed25519",
        readOnlyMode: true,
        status: "disconnected",
        lastError: null,
        updatedAt: now,
      },
    ],
  };
}

function loadStoredWorkspaceData(): PersistedWebData {
  const fallback = createFreshWorkspaceData();
  if (typeof window === "undefined") return fallback;
  try {
    const raw = localStorage.getItem(STORAGE_STATE_KEY);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw) as Partial<PersistedWebData>;
    if (!Array.isArray(parsed.conversations) || !parsed.nodesByConv) {
      return fallback;
    }
    return {
      models:
        Array.isArray(parsed.models) && parsed.models.length > 0
          ? parsed.models
          : fallback.models,
      conversations: parsed.conversations,
      nodesByConv: parsed.nodesByConv,
      spaces: Array.isArray(parsed.spaces) ? parsed.spaces : fallback.spaces,
      sshProfiles: Array.isArray(parsed.sshProfiles)
        ? parsed.sshProfiles
        : fallback.sshProfiles,
    };
  } catch {
    return fallback;
  }
}

function persistWorkspaceState(st: WebWorkspaceState): void {
  if (typeof window === "undefined") return;
  try {
    // Strip large inline base64 data URLs before persisting to avoid blowing 5MB localStorage quota
    const trimmedNodes: Record<string, Record<string, MessageNode>> = {};
    for (const [cid, map] of Object.entries(st.nodesByConv)) {
      const nextMap: Record<string, MessageNode> = {};
      for (const [nid, node] of Object.entries(map)) {
        nextMap[nid] = {
          ...node,
          attachments: node.attachments.map((att) =>
            att.dataUrlOrPath.length > 64_000
              ? { ...att, dataUrlOrPath: "" }
              : att,
          ),
        };
      }
      trimmedNodes[cid] = nextMap;
    }
    const payload: PersistedWebData = {
      models: st.models,
      conversations: st.conversations,
      nodesByConv: trimmedNodes,
      spaces: st.spaces,
      sshProfiles: st.sshProfiles,
    };
    localStorage.setItem(STORAGE_STATE_KEY, JSON.stringify(payload));
  } catch {
    // ignore quota errors gracefully
  }
}

let webState: WebWorkspaceState | null = null;
function getWebState(): WebWorkspaceState {
  if (!webState) {
    const config = loadStoredConfig();
    const persisted = loadStoredWorkspaceData();
    webState = {
      config,
      ...persisted,
      offloadedRefs: {},
      pendingApprovals: new Map(),
      activeRuns: new Map(),
    };
  }
  return webState;
}

function buildActivePath(
  conv: Conversation,
  nodes: Record<string, MessageNode>,
): MessageNode[] {
  const path: MessageNode[] = [];
  let cursor = conv.rootMessageId;
  const visited = new Set<string>();
  while (cursor && !visited.has(cursor)) {
    visited.add(cursor);
    const node = nodes[cursor];
    if (!node) break;
    path.push(node);
    const nextId =
      node.activeChildId ??
      (node.childrenIds.length > 0
        ? node.childrenIds[node.childrenIds.length - 1]
        : null);
    cursor = nextId;
  }
  return path;
}

function buildPathToNode(
  nodes: Record<string, MessageNode>,
  targetId: string,
): MessageNode[] {
  const chain: MessageNode[] = [];
  let cursor: string | null = targetId;
  const visited = new Set<string>();
  while (cursor && !visited.has(cursor)) {
    visited.add(cursor);
    const node: MessageNode | undefined = nodes[cursor];
    if (!node) break;
    chain.unshift(node);
    cursor = node.parentId;
  }
  return chain;
}

function computeBudget(
  conv: Conversation,
  activePath: MessageNode[],
  config: GlobalConfig,
  models: ModelSpec[],
  offloadedRefsCount: number,
): TokenBudget {
  const model =
    models.find((m) => m.id === conv.activeModel) ??
    synthesizeModelSpec(conv.activeModel, DEFAULT_MODELS);
  const preset = DEFAULT_PRESETS.find((p) => p.id === conv.presetId);
  const systemProtocolTokens = 320;
  const globalRulesTokens = config.globalUserRules.trim()
    ? estimateTokens(config.globalUserRules)
    : 0;
  const presetTokens = preset ? estimateTokens(preset.systemPrompt) : 0;
  const summaryTokens = conv.rollingSummary
    ? estimateTokens(conv.rollingSummary)
    : 0;
  const ragTokens = 0;

  let historyTokens = 0;
  let mutedSavedTokens = 0;
  for (const node of activePath) {
    const cost =
      estimateTokens(node.content) +
      4 +
      (node.attachments.length > 0 ? node.attachments.length * 256 : 0);
    if (node.mutedFromContext) {
      mutedSavedTokens += cost;
    } else {
      historyTokens += cost;
    }
  }

  const totalContextTokens =
    systemProtocolTokens +
    globalRulesTokens +
    presetTokens +
    summaryTokens +
    ragTokens +
    historyTokens;
  const utilizationPct = Number(
    Math.min(100, (totalContextTokens / model.contextWindow) * 100).toFixed(2),
  );

  return {
    systemProtocolTokens,
    globalRulesTokens,
    presetTokens,
    historyTokens,
    mutedSavedTokens,
    summaryTokens,
    ragTokens,
    offloadedRefsCount,
    totalContextTokens,
    contextWindow: model.contextWindow,
    utilizationPct,
  };
}

function detectBrowserRisk(actions: BrowserAction[]): {
  category: RiskCategory;
  summary: string;
  targetUrl: string | null;
} | null {
  const joined = actions.map((a) => JSON.stringify(a).toLowerCase()).join(" ");
  let targetUrl: string | null = null;
  for (const a of actions) {
    if (a.type === "navigate") targetUrl = a.url;
  }
  if (
    /(pay|checkout|purchase|stripe|billing|place.?order|confirm.?order)/.test(
      joined,
    )
  ) {
    return {
      category: "payment",
      summary:
        "Detected payment / checkout interaction requiring explicit user approval.",
      targetUrl,
    };
  }
  if (/(delete|remove|purge|destroy|drop)/.test(joined)) {
    return {
      category: "delete_data",
      summary: "Detected destructive data deletion action.",
      targetUrl,
    };
  }
  if (/(captcha|recaptcha|turnstile|2fa|otp|verify)/.test(joined)) {
    return {
      category: "captcha_or_2fa",
      summary:
        "Detected CAPTCHA or 2FA challenge requiring human intervention.",
      targetUrl,
    };
  }
  if (/(send|email|submit|publish|post)/.test(joined)) {
    return {
      category: "send_communication",
      summary: "Detected outbound communication or external form submission.",
      targetUrl,
    };
  }
  return null;
}

function detectSshRisk(
  host: string,
  command: string,
  readOnlyMode: boolean,
): { category: RiskCategory; summary: string } | null {
  const lower = command.trim().toLowerCase();
  const destructive =
    /(rm\s+-[rf]|mkfs|dd\s+if=|shutdown|reboot|systemctl\s+(stop|restart|disable)|iptables|>\s*\/etc\/|chmod\s+-r|chown\s+-r|kill\s+-9|docker\s+rm|\bsudo\b|drop\s+table|\btruncate\b)/;
  if (destructive.test(lower)) {
    return {
      category: "high_risk_ssh",
      summary: `Destructive or privileged SSH command on ${host} intercepted by HITL guardrail.`,
    };
  }
  if (readOnlyMode) {
    const mutating =
      /(>>?|(?:\|\s*)?tee\b|sed\s+-i|\bmv\b|\bcp\b|\bmkdir\b|\btouch\b|\bapt(-get)?\b|\byum\b|\bbrew\b|\brm\b)/;
    if (mutating.test(lower)) {
      return {
        category: "high_risk_ssh",
        summary: `Read-only SSH mode blocked mutating command on ${host}; explicit approval required.`,
      };
    }
  }
  return null;
}

function sleep(ms: number): Promise<void> {
  return new Promise((r) => setTimeout(r, ms));
}

function isRetryableGatewayError(message: string): boolean {
  const lower = message.toLowerCase();
  return (
    lower.includes("http 429") ||
    lower.includes("http 500") ||
    lower.includes("http 502") ||
    lower.includes("http 503") ||
    lower.includes("http 504") ||
    lower.includes("stream interrupted") ||
    lower.includes("overloaded") ||
    lower.includes("network") ||
    lower.includes("failed to fetch") ||
    lower.includes("econnreset") ||
    lower.includes("timed out")
  );
}

async function runLiveWebGatewayTurn(params: {
  runId: string;
  conversationId: string;
  userMessageId: string;
  assistantMessageId: string;
  modelId: string;
  enableThinking: boolean;
  enableBrowser: boolean;
  controller: AbortController;
}): Promise<void> {
  const st = getWebState();
  const {
    runId,
    conversationId,
    userMessageId,
    assistantMessageId,
    modelId,
    enableThinking,
    controller,
  } = params;

  const conv = st.conversations.find((c) => c.id === conversationId);
  const nodes = st.nodesByConv[conversationId] ?? {};
  const assistantNode = nodes[assistantMessageId];
  const userNode = nodes[userMessageId];

  if (!conv || !assistantNode || !userNode) {
    st.activeRuns.delete(runId);
    return;
  }

  try {
    if (controller.signal.aborted) return;
    webBus.emit("harness:phase", {
      runId,
      conversationId,
      messageId: assistantMessageId,
      phase: "compiling_prompt",
      detail: "Compiling layered context & pruning muted turns",
    });

    const baseUrl = st.config.gatewayBaseUrl.trim();
    const apiKey = st.config.apiKey.trim();
    if (!baseUrl || (!apiKey && !isLocalGatewayUrl(baseUrl))) {
      throw new Error(
        "Gateway API Key not configured. Open Settings (⌘,) to add your Gateway URL & API Key.",
      );
    }

    const preset =
      DEFAULT_PRESETS.find((p) => p.id === conv.presetId) ?? null;
    const systemPrompt = buildSystemPrompt({
      globalUserRules: st.config.globalUserRules,
      preset,
      rollingSummary: conv.rollingSummary,
    });
    const historyNodes = buildPathToNode(nodes, userMessageId);

    const maxRetries = Math.max(0, Math.min(3, st.config.maxSelfHealRetries));
    let attempt = 0;
    let streamResult: Awaited<ReturnType<typeof streamGatewayChat>> | null = null;

    while (true) {
      if (controller.signal.aborted) return;

      try {
        webBus.emit("harness:phase", {
          runId,
          conversationId,
          messageId: assistantMessageId,
          phase: "streaming",
          detail: `Live stream · ${modelId}`,
        });

        streamResult = await streamGatewayChat({
          config: st.config,
          modelId,
          systemPrompt,
          historyNodes,
          enableThinking,
          signal: controller.signal,
          onReasoning: (delta) => {
            assistantNode.reasoning = (assistantNode.reasoning ?? "") + delta;
            webBus.emit("harness:reasoning", {
              runId,
              conversationId,
              messageId: assistantMessageId,
              delta,
            });
          },
          onDelta: (delta) => {
            assistantNode.content += delta;
            webBus.emit("harness:delta", {
              runId,
              conversationId,
              messageId: assistantMessageId,
              delta,
            });
          },
        });
        break;
      } catch (err) {
        if (controller.signal.aborted) {
          persistWorkspaceState(st);
          return;
        }
        const message = err instanceof Error ? err.message : String(err);
        if (attempt < maxRetries && isRetryableGatewayError(message)) {
          attempt += 1;
          assistantNode.content = "";
          assistantNode.reasoning = enableThinking ? "" : null;
          webBus.emit("harness:phase", {
            runId,
            conversationId,
            messageId: assistantMessageId,
            phase: "self_healing",
            detail: `Retrying (${attempt}/${maxRetries}) after transient gateway error`,
          });
          webBus.emit("harness:error", {
            runId,
            conversationId,
            messageId: assistantMessageId,
            message,
            retryAttempt: attempt,
            terminal: false,
          });
          await sleep(600 * attempt);
          continue;
        }
        throw err;
      }
    }

    if (controller.signal.aborted || !streamResult) {
      persistWorkspaceState(st);
      return;
    }

    const modelSpec =
      st.models.find((m) => m.id === modelId) ??
      synthesizeModelSpec(modelId, DEFAULT_MODELS);
    const costUsd = Number(
      (
        (streamResult.promptTokens / 1000) * modelSpec.inputPricePer1k +
        (streamResult.completionTokens / 1000) * modelSpec.outputPricePer1k
      ).toFixed(6),
    );
    const tokenUsage: TokenUsage = {
      promptTokens: streamResult.promptTokens,
      completionTokens: streamResult.completionTokens,
      totalTokens: streamResult.promptTokens + streamResult.completionTokens,
      costUsd,
    };

    assistantNode.tokenUsage = tokenUsage;
    assistantNode.reasoningDurationMs = streamResult.reasoningDurationMs;
    if (!assistantNode.reasoning) {
      assistantNode.reasoning = null;
    }

    st.config.balanceUsd = Math.max(
      0,
      Number((st.config.balanceUsd - costUsd).toFixed(6)),
    );
    saveStoredConfig(st.config);

    conv.updatedAt = new Date().toISOString();
    if (conv.title === "New Chat" || conv.title === "New Conversation") {
      const cleanTitle = userNode.content.replace(/\s+/g, " ").trim();
      conv.title = cleanTitle.slice(0, 46) || "New Chat";
    }
    persistWorkspaceState(st);

    const updatedBudget = computeBudget(
      conv,
      buildActivePath(conv, nodes),
      st.config,
      st.models,
      Object.keys(st.offloadedRefs).length,
    );

    webBus.emit("harness:phase", {
      runId,
      conversationId,
      messageId: assistantMessageId,
      phase: "completed",
      detail: null,
    });
    webBus.emit("harness:done", {
      runId,
      conversationId,
      messageId: assistantMessageId,
      usage: tokenUsage,
      balanceUsd: st.config.balanceUsd,
      budget: updatedBudget,
      reasoningDurationMs: streamResult.reasoningDurationMs,
    });
  } catch (err) {
    if (controller.signal.aborted) {
      persistWorkspaceState(st);
      return;
    }
    const message = err instanceof Error ? err.message : String(err);
    if (!assistantNode.content.trim()) {
      const errMarkdown = `> **Request failed (\`${modelId}\`):** ${message}`;
      assistantNode.content = errMarkdown;
      persistWorkspaceState(st);
      webBus.emit("harness:delta", {
        runId,
        conversationId,
        messageId: assistantMessageId,
        delta: errMarkdown,
      });
    }
    webBus.emit("harness:error", {
      runId,
      conversationId,
      messageId: assistantMessageId,
      message,
      terminal: true,
    });
    webBus.emit("harness:phase", {
      runId,
      conversationId,
      messageId: assistantMessageId,
      phase: "failed",
      detail: message,
    });
  } finally {
    st.activeRuns.delete(runId);
  }
}

// ---------------------------------------------------------------------------
// Public Typed IPC API (Tauri Native IPC + Real Web Gateway Mode)
// ---------------------------------------------------------------------------

export const ipc = {
  async getConfig(): Promise<GlobalConfig> {
    if (isTauriRuntime()) return invoke<GlobalConfig>("get_config");
    return { ...getWebState().config };
  },

  async saveConfig(config: GlobalConfig): Promise<GlobalConfig> {
    if (isTauriRuntime()) return invoke<GlobalConfig>("save_config", { config });
    const st = getWebState();
    st.config = {
      ...config,
      gatewayBaseUrl: config.gatewayBaseUrl.trim().replace(/\/+$/, ""),
      apiKey: config.apiKey.trim(),
    };
    saveStoredConfig(st.config);
    return { ...st.config };
  },

  async listModels(): Promise<ModelSpec[]> {
    if (isTauriRuntime()) return invoke<ModelSpec[]>("list_models");
    return structuredClone(getWebState().models);
  },

  async syncGatewayModels(): Promise<ModelSpec[]> {
    if (isTauriRuntime()) return invoke<ModelSpec[]>("sync_gateway_models");
    const st = getWebState();
    const { models } = await fetchGatewayModels(st.config, DEFAULT_MODELS);
    st.models = models;
    persistWorkspaceState(st);
    return structuredClone(models);
  },

  async testGatewayConnection(
    overrideConfig?: Partial<GlobalConfig>,
  ): Promise<GatewayTestResult> {
    const start = Date.now();
    try {
      if (isTauriRuntime()) {
        let previousCfg: GlobalConfig | null = null;
        if (overrideConfig) {
          previousCfg = await invoke<GlobalConfig>("get_config");
          await invoke<GlobalConfig>("save_config", {
            config: { ...previousCfg, ...overrideConfig },
          });
        }
        try {
          const models = await invoke<ModelSpec[]>("sync_gateway_models");
          return {
            ok: true,
            latencyMs: Math.max(1, Date.now() - start),
            modelCount: models.length,
            models,
          };
        } catch (err) {
          // Restore prior persisted config if the test probe failed
          if (previousCfg) {
            await invoke<GlobalConfig>("save_config", { config: previousCfg }).catch(
              () => {},
            );
          }
          throw err;
        }
      }
      const st = getWebState();
      const cfg: GlobalConfig = overrideConfig
        ? { ...st.config, ...overrideConfig }
        : st.config;
      const { models, latencyMs } = await fetchGatewayModels(cfg, DEFAULT_MODELS);
      st.models = models;
      persistWorkspaceState(st);
      return {
        ok: true,
        latencyMs,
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
    if (isTauriRuntime()) return invoke<ScenarioPreset[]>("list_presets");
    return DEFAULT_PRESETS;
  },

  async listConversations(query: string | null = null): Promise<Conversation[]> {
    if (isTauriRuntime()) {
      return invoke<Conversation[]>("list_conversations", { query });
    }
    const st = getWebState();
    const q = (query ?? "").trim().toLowerCase();
    return st.conversations
      .filter((c) => !q || c.title.toLowerCase().includes(q))
      .sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
  },

  async createConversation(params: {
    title?: string | null;
    model?: string | null;
    presetId?: string | null;
  }): Promise<Conversation> {
    if (isTauriRuntime()) {
      return invoke<Conversation>("create_conversation", {
        title: params.title ?? null,
        model: params.model ?? null,
        presetId: params.presetId ?? null,
      });
    }
    const st = getWebState();
    const now = new Date().toISOString();
    const conv: Conversation = {
      id: makeUuid("conv"),
      title: params.title?.trim() || "New Chat",
      activeModel: params.model || st.config.defaultModel,
      presetId: params.presetId ?? null,
      rootMessageId: null,
      rollingSummary: null,
      createdAt: now,
      updatedAt: now,
    };
    st.conversations.unshift(conv);
    st.nodesByConv[conv.id] = {};
    persistWorkspaceState(st);
    return { ...conv };
  },

  async renameConversation(
    conversationId: string,
    title: string,
  ): Promise<Conversation | null> {
    const clean = title.trim();
    if (!clean) return null;
    if (isTauriRuntime()) {
      try {
        return await invoke<Conversation>("rename_conversation", {
          conversationId,
          title: clean,
        });
      } catch {
        return null;
      }
    }
    const st = getWebState();
    const conv = st.conversations.find((c) => c.id === conversationId);
    if (!conv) return null;
    conv.title = clean;
    conv.updatedAt = new Date().toISOString();
    persistWorkspaceState(st);
    return { ...conv };
  },

  async deleteConversation(conversationId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>("delete_conversation", { conversationId });
    }
    const st = getWebState();
    st.conversations = st.conversations.filter((c) => c.id !== conversationId);
    delete st.nodesByConv[conversationId];
    persistWorkspaceState(st);
    return true;
  },

  async updateConversationPreset(params: {
    conversationId: string;
    presetId: string | null;
  }): Promise<Conversation> {
    if (isTauriRuntime()) {
      return invoke<Conversation>("update_conversation_preset", params);
    }
    const st = getWebState();
    const conv = st.conversations.find((c) => c.id === params.conversationId);
    if (!conv) throw new Error("Conversation not found");
    conv.presetId = params.presetId;
    conv.updatedAt = new Date().toISOString();
    persistWorkspaceState(st);
    return { ...conv };
  },

  async updateConversationModel(
    conversationId: string,
    model: string,
  ): Promise<Conversation | null> {
    const clean = model.trim();
    if (!clean) return null;
    if (isTauriRuntime()) {
      try {
        return await invoke<Conversation>("update_conversation_model", {
          conversationId,
          model: clean,
        });
      } catch {
        return null;
      }
    }
    const st = getWebState();
    const conv = st.conversations.find((c) => c.id === conversationId);
    if (!conv) return null;
    conv.activeModel = clean;
    conv.updatedAt = new Date().toISOString();
    persistWorkspaceState(st);
    return { ...conv };
  },

  async compactConversation(
    conversationId: string,
  ): Promise<ConversationTreeView> {
    if (isTauriRuntime()) {
      return invoke<ConversationTreeView>("compact_conversation", {
        conversationId,
      });
    }
    const st = getWebState();
    const conv = st.conversations.find((c) => c.id === conversationId);
    if (!conv) throw new Error("Conversation not found");
    const nodes = st.nodesByConv[conversationId] ?? {};
    const activePath = buildActivePath(conv, nodes);
    const keepRecent = 2;
    const toCompact = activePath
      .slice(0, Math.max(0, activePath.length - keepRecent))
      .filter((n) => !n.mutedFromContext);

    const facts =
      toCompact.length > 0
        ? toCompact
            .map(
              (n) =>
                `- [${n.role}] ${n.content.replace(/\s+/g, " ").slice(0, 110)}`,
            )
            .join("\n")
        : "- Active conversation anchored with current turns retained verbatim.";

    for (const n of toCompact) {
      if (nodes[n.id]) nodes[n.id].mutedFromContext = true;
    }

    conv.rollingSummary = [
      `## Goal & Constraints`,
      `- Thread: ${conv.title} (model: ${conv.activeModel})`,
      `## Confirmed Facts`,
      facts,
      `## Key State / Refs`,
      `- Offloaded refs: ${Object.keys(st.offloadedRefs).length}`,
      `## Open Questions`,
      `- Continue from the active tail without re-sending compacted turns.`,
    ].join("\n");
    conv.updatedAt = new Date().toISOString();
    persistWorkspaceState(st);

    return ipc.getConversationTree(conversationId);
  },

  async fetchOffloadedRef(refId: string): Promise<OffloadedRef> {
    if (isTauriRuntime()) {
      return invoke<OffloadedRef>("fetch_offloaded_ref", { refId });
    }
    const st = getWebState();
    const found = st.offloadedRefs[refId];
    if (!found) throw new Error(`Offloaded ref ${refId} not found`);
    return { ...found };
  },

  async ragFuseAndSelect(params: {
    lists: RagDoc[][];
    lambda: number;
    budgetTokens: number;
    limit: number;
  }): Promise<RagDoc[]> {
    if (isTauriRuntime()) {
      return invoke<RagDoc[]>("rag_fuse_and_select", params);
    }
    const scores = new Map<string, { doc: RagDoc; score: number }>();
    const k = 60;
    for (const list of params.lists) {
      list.forEach((doc, idx) => {
        const prev = scores.get(doc.id);
        const add = 1 / (k + idx + 1);
        if (prev) prev.score += add;
        else scores.set(doc.id, { doc, score: add });
      });
    }
    const ranked = Array.from(scores.values())
      .sort((a, b) => b.score - a.score)
      .slice(0, params.limit);
    const out: RagDoc[] = [];
    let used = 0;
    for (const item of ranked) {
      if (used + item.doc.tokens <= params.budgetTokens) {
        out.push({ ...item.doc, score: item.score });
        used += item.doc.tokens;
      }
    }
    return out;
  },

  async getConversationTree(
    conversationId: string,
  ): Promise<ConversationTreeView> {
    if (isTauriRuntime()) {
      return invoke<ConversationTreeView>("get_conversation_tree", {
        conversationId,
      });
    }
    const st = getWebState();
    const conv = st.conversations.find((c) => c.id === conversationId);
    if (!conv) throw new Error(`Conversation ${conversationId} not found`);
    const nodes = st.nodesByConv[conversationId] ?? {};
    const activePath = buildActivePath(conv, nodes);
    const budget = computeBudget(
      conv,
      activePath,
      st.config,
      st.models,
      Object.keys(st.offloadedRefs).length,
    );
    return {
      conversation: { ...conv },
      nodes: structuredClone(nodes),
      activePath: structuredClone(activePath),
      budget,
    };
  },

  async switchBranch(params: {
    conversationId: string;
    parentId: string;
    childId: string;
  }): Promise<ConversationTreeView> {
    if (isTauriRuntime()) {
      return invoke<ConversationTreeView>("switch_branch", params);
    }
    const st = getWebState();
    const nodes = st.nodesByConv[params.conversationId];
    if (!nodes || !nodes[params.parentId]) {
      throw new Error("Parent message not found");
    }
    const parent = nodes[params.parentId];
    if (!parent.childrenIds.includes(params.childId)) {
      throw new Error("Child branch does not belong to parent");
    }
    parent.activeChildId = params.childId;
    persistWorkspaceState(st);
    return ipc.getConversationTree(params.conversationId);
  },

  async forkConversation(params: {
    conversationId: string;
    fromMessageId: string;
  }): Promise<Conversation> {
    if (isTauriRuntime()) {
      return invoke<Conversation>("fork_conversation", params);
    }
    const st = getWebState();
    const srcConv = st.conversations.find(
      (c) => c.id === params.conversationId,
    );
    if (!srcConv) throw new Error("Source conversation not found");
    const srcNodes = st.nodesByConv[params.conversationId] ?? {};

    const chain: MessageNode[] = [];
    let cur: MessageNode | undefined = srcNodes[params.fromMessageId];
    while (cur) {
      chain.unshift(cur);
      cur = cur.parentId ? srcNodes[cur.parentId] : undefined;
    }

    const now = new Date().toISOString();
    const newConvId = makeUuid("conv");
    const clonedNodes: Record<string, MessageNode> = {};
    let prevNewId: string | null = null;
    let newRootId: string | null = null;

    for (const orig of chain) {
      const newId = makeUuid("msg");
      if (!newRootId) newRootId = newId;
      clonedNodes[newId] = {
        ...structuredClone(orig),
        id: newId,
        conversationId: newConvId,
        parentId: prevNewId,
        childrenIds: [],
        activeChildId: null,
      };
      if (prevNewId) {
        clonedNodes[prevNewId].childrenIds.push(newId);
        clonedNodes[prevNewId].activeChildId = newId;
      }
      prevNewId = newId;
    }

    const forked: Conversation = {
      id: newConvId,
      title: `${srcConv.title} (Fork)`,
      activeModel: srcConv.activeModel,
      presetId: srcConv.presetId,
      rootMessageId: newRootId,
      rollingSummary: srcConv.rollingSummary,
      createdAt: now,
      updatedAt: now,
    };
    st.conversations.unshift(forked);
    st.nodesByConv[newConvId] = clonedNodes;
    persistWorkspaceState(st);
    return { ...forked };
  },

  async setMessageMuted(params: {
    conversationId: string;
    messageId: string;
    muted: boolean;
  }): Promise<TokenBudget> {
    if (isTauriRuntime()) {
      return invoke<TokenBudget>("set_message_muted", params);
    }
    const st = getWebState();
    const nodes = st.nodesByConv[params.conversationId];
    if (!nodes || !nodes[params.messageId]) {
      throw new Error("Message not found");
    }
    nodes[params.messageId].mutedFromContext = params.muted;
    persistWorkspaceState(st);
    const tree = await ipc.getConversationTree(params.conversationId);
    return tree.budget;
  },

  async getTokenBudget(conversationId: string): Promise<TokenBudget> {
    if (isTauriRuntime()) {
      return invoke<TokenBudget>("get_token_budget", { conversationId });
    }
    const tree = await ipc.getConversationTree(conversationId);
    return tree.budget;
  },

  async enhancePrompt(params: {
    rawPrompt: string;
    presetId: string | null;
    modelId?: string;
  }): Promise<EnhancePromptResponse> {
    if (isTauriRuntime()) {
      return invoke<EnhancePromptResponse>("enhance_prompt", {
        rawPrompt: params.rawPrompt,
        presetId: params.presetId,
        modelId: params.modelId ?? null,
      });
    }
    const st = getWebState();
    const preset =
      DEFAULT_PRESETS.find((p) => p.id === params.presetId) ?? null;
    const cfg = params.modelId
      ? { ...st.config, defaultModel: params.modelId }
      : st.config;
    return enhancePromptViaGateway({
      config: cfg,
      rawPrompt: params.rawPrompt,
      preset,
    });
  },

  async sendMessage(req: SendMessageRequest): Promise<RunStartedResponse> {
    if (isTauriRuntime()) {
      return invoke<RunStartedResponse>("send_message", { req });
    }
    const st = getWebState();
    const conv = st.conversations.find((c) => c.id === req.conversationId);
    if (!conv) throw new Error("Conversation not found");
    conv.activeModel = req.model;
    conv.presetId = req.presetId;

    const nodes =
      st.nodesByConv[req.conversationId] ??
      (st.nodesByConv[req.conversationId] = {});
    const now = new Date().toISOString();
    const userMessageId = makeUuid("msg-u");
    const assistantMessageId = makeUuid("msg-a");
    const runId = makeUuid("run");

    const userNode: MessageNode = {
      id: userMessageId,
      conversationId: req.conversationId,
      parentId: req.parentId,
      childrenIds: [assistantMessageId],
      activeChildId: assistantMessageId,
      role: "user",
      model: null,
      content: req.content,
      reasoning: null,
      reasoningDurationMs: null,
      mutedFromContext: false,
      attachments: req.attachments,
      tokenUsage: null,
      createdAt: now,
    };

    const assistantNode: MessageNode = {
      id: assistantMessageId,
      conversationId: req.conversationId,
      parentId: userMessageId,
      childrenIds: [],
      activeChildId: null,
      role: "assistant",
      model: req.model,
      content: "",
      reasoning: req.enableThinking ? "" : null,
      reasoningDurationMs: null,
      mutedFromContext: false,
      attachments: [],
      tokenUsage: null,
      createdAt: now,
    };

    nodes[userMessageId] = userNode;
    nodes[assistantMessageId] = assistantNode;

    if (req.parentId && nodes[req.parentId]) {
      nodes[req.parentId].childrenIds.push(userMessageId);
      nodes[req.parentId].activeChildId = userMessageId;
    } else if (!conv.rootMessageId) {
      conv.rootMessageId = userMessageId;
    }
    persistWorkspaceState(st);

    const controller = new AbortController();
    st.activeRuns.set(runId, {
      controller,
      conversationId: req.conversationId,
      messageId: assistantMessageId,
    });

    // Defer execution to the next macrotask so callers finish awaiting sendMessage
    // and hydrate treeView/activeRunId before any synchronous phase/error events fire.
    setTimeout(() => {
      void runLiveWebGatewayTurn({
        runId,
        conversationId: req.conversationId,
        userMessageId,
        assistantMessageId,
        modelId: req.model,
        enableThinking: req.enableThinking,
        enableBrowser: req.enableBrowser,
        controller,
      });
    }, 0);

    return { runId, userMessageId, assistantMessageId };
  },

  async retryMessageWithModel(
    req: RetryMessageRequest,
  ): Promise<RunStartedResponse> {
    if (isTauriRuntime()) {
      return invoke<RunStartedResponse>("retry_message_with_model", { req });
    }
    const st = getWebState();
    const conv = st.conversations.find((c) => c.id === req.conversationId);
    const nodes = st.nodesByConv[req.conversationId];
    if (!conv || !nodes) throw new Error("Conversation not found");
    const target = nodes[req.targetAssistantId];
    if (!target || !target.parentId || !nodes[target.parentId]) {
      throw new Error("Target assistant message or parent not found");
    }
    const parentUser = nodes[target.parentId];
    const now = new Date().toISOString();
    const assistantMessageId = makeUuid("msg-a");
    const runId = makeUuid("run");

    const sibling: MessageNode = {
      id: assistantMessageId,
      conversationId: req.conversationId,
      parentId: parentUser.id,
      childrenIds: [],
      activeChildId: null,
      role: "assistant",
      model: req.model,
      content: "",
      reasoning: req.enableThinking ? "" : null,
      reasoningDurationMs: null,
      mutedFromContext: false,
      attachments: [],
      tokenUsage: null,
      createdAt: now,
    };

    nodes[assistantMessageId] = sibling;
    parentUser.childrenIds.push(assistantMessageId);
    parentUser.activeChildId = assistantMessageId;
    conv.activeModel = req.model;
    persistWorkspaceState(st);

    const controller = new AbortController();
    st.activeRuns.set(runId, {
      controller,
      conversationId: req.conversationId,
      messageId: assistantMessageId,
    });

    setTimeout(() => {
      void runLiveWebGatewayTurn({
        runId,
        conversationId: req.conversationId,
        userMessageId: parentUser.id,
        assistantMessageId,
        modelId: req.model,
        enableThinking: req.enableThinking,
        enableBrowser: req.enableBrowser,
        controller,
      });
    }, 0);

    return { runId, userMessageId: parentUser.id, assistantMessageId };
  },

  async cancelRun(runId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>("cancel_run", { runId });
    }
    const st = getWebState();
    const active = st.activeRuns.get(runId);
    if (active) {
      active.controller.abort();
      st.activeRuns.delete(runId);
      persistWorkspaceState(st);
    }
    webBus.emit("harness:phase", {
      runId,
      conversationId: active?.conversationId ?? st.conversations[0]?.id ?? "",
      messageId: active?.messageId,
      phase: "cancelled",
      detail: "Cancelled by user",
    });
    return Boolean(active);
  },

  async listBrowserSpaces(): Promise<BrowserSpaceState[]> {
    if (isTauriRuntime()) {
      return invoke<BrowserSpaceState[]>("list_browser_spaces");
    }
    return structuredClone(getWebState().spaces);
  },

  async allocateBrowserSpace(
    conversationId: string | null = null,
  ): Promise<BrowserSpaceState> {
    if (isTauriRuntime()) {
      return invoke<BrowserSpaceState>("allocate_browser_space", {
        conversationId,
      });
    }
    const st = getWebState();
    const num = st.spaces.length + 1;
    const space: BrowserSpaceState = {
      spaceId: `space-${Date.now().toString(36).slice(-4)}`,
      conversationId,
      url: "about:blank",
      title: `ego lite Space #${num}`,
      status: "idle",
      lastSnapshotSummary: "Fresh isolated Space ready for compound actions.",
      screenshotBase64: null,
      updatedAt: new Date().toISOString(),
    };
    st.spaces.push(space);
    persistWorkspaceState(st);
    webBus.emit("browser:space_updated", { ...space });
    return { ...space };
  },

  async releaseBrowserSpace(spaceId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>("release_browser_space", { spaceId });
    }
    const st = getWebState();
    st.spaces = st.spaces.filter((s) => s.spaceId !== spaceId);
    persistWorkspaceState(st);
    return true;
  },

  async executeBrowserScript(
    req: ExecuteBrowserScriptRequest,
  ): Promise<BrowserExecResult> {
    if (isTauriRuntime()) {
      return invoke<BrowserExecResult>("execute_browser_script", { req });
    }
    const st = getWebState();
    const space = st.spaces.find((s) => s.spaceId === req.spaceId);
    if (!space) throw new Error(`Space ${req.spaceId} not found`);

    const risk = detectBrowserRisk(req.actions);
    if (risk) {
      space.status = "awaiting_approval";
      space.updatedAt = new Date().toISOString();
      webBus.emit("browser:space_updated", { ...space });

      const approvalReq: ApprovalRequest = {
        requestId: makeUuid("hitl"),
        conversationId: req.conversationId ?? st.conversations[0]?.id ?? "",
        spaceId: req.spaceId,
        category: risk.category,
        summary: risk.summary,
        targetUrl: risk.targetUrl ?? space.url,
        actionsPreview: req.actions.map((a) => {
          if (a.type === "navigate") return `navigate -> ${a.url}`;
          if (a.type === "click") return `click(${a.selector})`;
          if (a.type === "fill") return `fill(${a.selector}, "${a.value}")`;
          if (a.type === "wait")
            return `wait(${a.selector ?? `${a.ms ?? 300}ms`})`;
          if (a.type === "eval_js") return `eval_js(${a.script.slice(0, 48)})`;
          return `snapshot(max=${a.max_chars ?? 2400})`;
        }),
        createdAt: new Date().toISOString(),
      };

      const approved = await new Promise<boolean>((resolve) => {
        st.pendingApprovals.set(approvalReq.requestId, {
          req: approvalReq,
          resolve,
        });
        webBus.emit("hitl:approval_required", approvalReq);
      });

      if (!approved) {
        space.status = "idle";
        space.updatedAt = new Date().toISOString();
        webBus.emit("browser:space_updated", { ...space });
        throw new Error(
          "ApprovalRejected: Action halted by user via HITL guardrail.",
        );
      }
    }

    space.status = "busy";
    space.updatedAt = new Date().toISOString();
    webBus.emit("browser:space_updated", { ...space });

    const stepLogs: string[] = [];
    let finalUrl = space.url;
    let liveTitle = "";
    let fetchedExcerpt = "";

    for (const action of req.actions) {
      if (action.type === "navigate") {
        finalUrl = action.url.startsWith("http")
          ? action.url
          : `https://${action.url}`;
        try {
          const res = await fetch("/api/gateway-proxy", {
            method: "GET",
            headers: {
              Accept: "text/html,application/xhtml+xml,text/plain",
              "x-prism-target-url": finalUrl,
            },
          });
          stepLogs.push(`[navigate] ${finalUrl} (${res.status})`);
          if (res.ok) {
            const html = await res.text();
            const titleMatch = /<title[^>]*>([\s\S]*?)<\/title>/i.exec(html);
            if (titleMatch?.[1]) {
              liveTitle = titleMatch[1].replace(/\s+/g, " ").trim();
            }
            const stripped = html
              .replace(/<script[\s\S]*?<\/script>/gi, " ")
              .replace(/<style[\s\S]*?<\/style>/gi, " ")
              .replace(/<[^>]+>/g, " ")
              .replace(/\s+/g, " ")
              .trim();
            fetchedExcerpt = stripped.slice(0, 1400);
          }
        } catch {
          stepLogs.push(`[navigate] ${finalUrl} (proxy unreachable)`);
        }
      } else if (action.type === "wait") {
        stepLogs.push(
          `[wait] ${action.selector ?? `${action.ms ?? 300}ms`} settled`,
        );
      } else if (action.type === "fill") {
        stepLogs.push(`[fill] ${action.selector} <- "${action.value}"`);
      } else if (action.type === "click") {
        stepLogs.push(`[click] ${action.selector}`);
      } else if (action.type === "eval_js") {
        stepLogs.push(`[eval_js] queued ${action.script.length} chars`);
      } else if (action.type === "snapshot") {
        stepLogs.push(
          `[snapshot] extracted semantic text <= ${action.max_chars ?? 2400} chars`,
        );
      }
    }

    let hostname = finalUrl;
    try {
      hostname = new URL(finalUrl).hostname;
    } catch {
      // keep raw
    }

    const semanticSnapshot = [
      `# ${liveTitle || hostname}`,
      `URL: ${finalUrl}`,
      ``,
      fetchedExcerpt
        ? fetchedExcerpt
        : `Executed ${req.actions.length} action(s) in Space (${space.spaceId}). Launch Tauri desktop runtime for full interactive Chromium screenshots.`,
    ].join("\n");

    space.url = finalUrl;
    space.title = liveTitle || `${hostname} · ego lite`;
    space.status = "idle";
    space.lastSnapshotSummary = req.taskDoneCleanup
      ? `Cleaned after read · ${liveTitle || hostname}`
      : semanticSnapshot.slice(0, 200);
    space.updatedAt = new Date().toISOString();
    persistWorkspaceState(st);
    webBus.emit("browser:space_updated", { ...space });

    return {
      spaceId: space.spaceId,
      url: space.url,
      title: space.title,
      semanticSnapshot,
      screenshotBase64: null,
      cleanedUp: req.taskDoneCleanup,
      stepLogs,
    };
  },

  // --- SSH Channel Commands ---

  async listSshProfiles(): Promise<SshProfile[]> {
    if (isTauriRuntime()) {
      return invoke<SshProfile[]>("list_ssh_profiles");
    }
    return structuredClone(getWebState().sshProfiles);
  },

  async saveSshProfile(profile: SshProfile): Promise<SshProfile> {
    if (isTauriRuntime()) {
      return invoke<SshProfile>("save_ssh_profile", { profile });
    }
    const st = getWebState();
    const next: SshProfile = {
      ...profile,
      id: profile.id || makeUuid("ssh"),
      updatedAt: new Date().toISOString(),
    };
    const idx = st.sshProfiles.findIndex((p) => p.id === next.id);
    if (idx >= 0) st.sshProfiles[idx] = next;
    else st.sshProfiles.push(next);
    persistWorkspaceState(st);
    webBus.emit("ssh:status_updated", { ...next });
    return { ...next };
  },

  async deleteSshProfile(profileId: string): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>("delete_ssh_profile", { profileId });
    }
    const st = getWebState();
    st.sshProfiles = st.sshProfiles.filter((p) => p.id !== profileId);
    persistWorkspaceState(st);
    return true;
  },

  async connectSshProfile(params: {
    profileId: string;
    readOnlyMode: boolean;
  }): Promise<SshProfile> {
    if (isTauriRuntime()) {
      return invoke<SshProfile>("connect_ssh_profile", params);
    }
    const st = getWebState();
    const prof = st.sshProfiles.find((p) => p.id === params.profileId);
    if (!prof) throw new Error(`SSH profile ${params.profileId} not found`);
    await sleep(160);
    prof.readOnlyMode = params.readOnlyMode;
    prof.status = params.readOnlyMode ? "readonly" : "connected";
    prof.lastError = null;
    prof.updatedAt = new Date().toISOString();
    persistWorkspaceState(st);
    webBus.emit("ssh:status_updated", { ...prof });
    return { ...prof };
  },

  async disconnectSshProfile(profileId: string): Promise<SshProfile> {
    if (isTauriRuntime()) {
      return invoke<SshProfile>("disconnect_ssh_profile", { profileId });
    }
    const st = getWebState();
    const prof = st.sshProfiles.find((p) => p.id === profileId);
    if (!prof) throw new Error(`SSH profile ${profileId} not found`);
    prof.status = "disconnected";
    prof.lastError = null;
    prof.updatedAt = new Date().toISOString();
    persistWorkspaceState(st);
    webBus.emit("ssh:status_updated", { ...prof });
    return { ...prof };
  },

  async executeSshCommand(req: SshExecRequest): Promise<SshExecResult> {
    if (isTauriRuntime()) {
      return invoke<SshExecResult>("execute_ssh_command", { req });
    }
    const st = getWebState();
    const prof = st.sshProfiles.find((p) => p.id === req.profileId);
    if (!prof) throw new Error(`SSH profile ${req.profileId} not found`);

    const risk = detectSshRisk(prof.host, req.command, prof.readOnlyMode);
    if (risk) {
      const approvalReq: ApprovalRequest = {
        requestId: makeUuid("hitl-ssh"),
        conversationId: req.conversationId ?? st.conversations[0]?.id ?? "",
        spaceId: null,
        category: risk.category,
        summary: risk.summary,
        targetUrl: `ssh://${prof.username}@${prof.host}:${prof.port}`,
        actionsPreview: [
          `host: ${prof.label} (${prof.username}@${prof.host}:${prof.port})`,
          `mode: ${prof.readOnlyMode ? "read-only" : "read-write"}`,
          `cmd: ${req.command}`,
        ],
        createdAt: new Date().toISOString(),
      };

      const approved = await new Promise<boolean>((resolve) => {
        st.pendingApprovals.set(approvalReq.requestId, {
          req: approvalReq,
          resolve,
        });
        webBus.emit("hitl:approval_required", approvalReq);
      });

      if (!approved) {
        throw new Error(
          "ApprovalRejected: High-risk SSH command rejected by user.",
        );
      }
    }

    const start = Date.now();
    await sleep(160);
    return {
      profileId: prof.id,
      host: prof.host,
      command: req.command,
      exitCode: 0,
      stdout: `[Web Browser Mode] Native SSH sockets require the Tauri desktop app.\nCommand validated by HITL guardrails: ${req.command}`,
      stderr: "",
      offloadedRefId: null,
      durationMs: Math.max(30, Date.now() - start),
    };
  },

  async resolveApproval(params: {
    requestId: string;
    approved: boolean;
    note?: string | null;
  }): Promise<boolean> {
    if (isTauriRuntime()) {
      return invoke<boolean>("resolve_approval", {
        requestId: params.requestId,
        approved: params.approved,
        note: params.note ?? null,
      });
    }
    const st = getWebState();
    const entry = st.pendingApprovals.get(params.requestId);
    if (!entry) return false;
    st.pendingApprovals.delete(params.requestId);
    entry.resolve(params.approved);
    webBus.emit("hitl:approval_resolved", {
      requestId: params.requestId,
      approved: params.approved,
      note: params.note ?? null,
    });
    return true;
  },

  async listPendingApprovals(): Promise<ApprovalRequest[]> {
    if (isTauriRuntime()) {
      return invoke<ApprovalRequest[]>("list_pending_approvals");
    }
    const st = getWebState();
    return Array.from(st.pendingApprovals.values()).map((v) => v.req);
  },

  async listen<K extends WorkspaceEventName>(
    event: K,
    handler: (payload: WorkspaceEventMap[K]) => void,
  ): Promise<UnlistenFn> {
    if (isTauriRuntime()) {
      return listen<WorkspaceEventMap[K]>(event, (ev) => handler(ev.payload));
    }
    return webBus.on(event, handler);
  },
};

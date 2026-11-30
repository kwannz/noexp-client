// Exact IPC contract aligned with Rust backend `#[serde(rename_all = "camelCase")]`

export type MessageRole = "system" | "user" | "assistant" | "tool";

export type AttachmentKind = "image" | "file";

export interface Attachment {
  id: string;
  kind: AttachmentKind;
  name: string;
  mimeType: string;
  dataUrlOrPath: string;
  sizeBytes: number;
}

export interface TokenUsage {
  promptTokens: number;
  completionTokens: number;
  totalTokens: number;
  costUsd: number;
}

export interface MessageNode {
  id: string;
  conversationId: string;
  parentId: string | null;
  childrenIds: string[];
  activeChildId: string | null;
  role: MessageRole;
  model: string | null;
  content: string;
  reasoning: string | null;
  reasoningDurationMs?: number | null;
  mutedFromContext: boolean;
  attachments: Attachment[];
  tokenUsage: TokenUsage | null;
  createdAt: string;
}

export interface Conversation {
  id: string;
  title: string;
  activeModel: string;
  presetId: string | null;
  rootMessageId: string | null;
  rollingSummary: string | null;
  createdAt: string;
  updatedAt: string;
}

export type ModelProvider = "openai" | "claude";

export interface ModelSpec {
  id: string;
  name: string;
  provider: ModelProvider | string;
  tags: string[];
  billingMultiplier: number;
  contextWindow: number;
  inputPricePer1k: number;
  outputPricePer1k: number;
}

export interface ScenarioPreset {
  id: string;
  title: string;
  subtitle: string;
  icon: string;
  systemPrompt: string;
  enabledTools: string[];
  defaultModel: string;
}

export interface GlobalConfig {
  gatewayBaseUrl: string;
  apiKey: string;
  globalUserRules: string;
  balanceUsd: number;
  defaultModel: string;
  maxSelfHealRetries: number;
}

export interface TokenBudget {
  systemProtocolTokens: number;
  globalRulesTokens: number;
  presetTokens: number;
  historyTokens: number;
  mutedSavedTokens: number;
  summaryTokens: number;
  ragTokens: number;
  offloadedRefsCount: number;
  totalContextTokens: number;
  contextWindow: number;
  utilizationPct: number;
}

export interface ConversationTreeView {
  conversation: Conversation;
  nodes: Record<string, MessageNode>;
  activePath: MessageNode[];
  budget: TokenBudget;
}

export interface RagDoc {
  id: string;
  source: string;
  content: string;
  tokens: number;
  score: number;
  vec: number[];
}

export interface OffloadedRef {
  refId: string;
  source: string;
  preview: string;
  content: string;
  totalChars: number;
  createdAt: string;
}

export type SshStatus = "disconnected" | "connected" | "readonly" | "error";

export interface SshProfile {
  id: string;
  label: string;
  host: string;
  port: number;
  username: string;
  identityFile: string | null;
  readOnlyMode: boolean;
  status: SshStatus;
  lastError: string | null;
  updatedAt: string;
}

export interface SshExecRequest {
  conversationId: string | null;
  profileId: string;
  command: string;
}

export interface SshExecResult {
  profileId: string;
  host: string;
  command: string;
  exitCode: number;
  stdout: string;
  stderr: string;
  offloadedRefId: string | null;
  durationMs: number;
}

export type HarnessPhase =
  | "idle"
  | "compiling_prompt"
  | "streaming"
  | "executing_tool"
  | "awaiting_approval"
  | "self_healing"
  | "completed"
  | "cancelled"
  | "failed";

export type RiskCategory =
  | "payment"
  | "send_communication"
  | "delete_data"
  | "captcha_or_2fa"
  | "external_submit"
  | "high_risk_ssh";

export interface ApprovalRequest {
  requestId: string;
  conversationId: string;
  spaceId: string | null;
  category: RiskCategory;
  summary: string;
  targetUrl: string | null;
  actionsPreview: string[];
  createdAt: string;
}

export type BrowserAction =
  | { type: "navigate"; url: string }
  | { type: "wait"; selector?: string | null; ms?: number | null }
  | { type: "fill"; selector: string; value: string }
  | { type: "click"; selector: string }
  | { type: "snapshot"; max_chars?: number | null }
  | { type: "eval_js"; script: string };

export type BrowserSpaceStatus =
  | "idle"
  | "busy"
  | "awaiting_approval"
  | "closed";

export interface BrowserSpaceState {
  spaceId: string;
  conversationId: string | null;
  url: string;
  title: string;
  status: BrowserSpaceStatus;
  lastSnapshotSummary: string | null;
  screenshotBase64: string | null;
  updatedAt: string;
}

export interface BrowserExecResult {
  spaceId: string;
  url: string;
  title: string;
  semanticSnapshot: string;
  screenshotBase64: string | null;
  cleanedUp: boolean;
  stepLogs: string[];
}

export interface SendMessageRequest {
  conversationId: string;
  parentId: string | null;
  content: string;
  model: string;
  presetId: string | null;
  attachments: Attachment[];
  enableThinking: boolean;
  enableBrowser: boolean;
}

export interface RetryMessageRequest {
  conversationId: string;
  targetAssistantId: string;
  model: string;
  enableThinking: boolean;
  enableBrowser: boolean;
}

export interface RunStartedResponse {
  runId: string;
  userMessageId: string | null;
  assistantMessageId: string;
}

export interface EnhancePromptResponse {
  enhancedPrompt: string;
  usedGateway: boolean;
}

export interface ExecuteBrowserScriptRequest {
  conversationId: string | null;
  spaceId: string;
  actions: BrowserAction[];
  taskDoneCleanup: boolean;
}

// --- Event Payloads ---

export interface HarnessPhaseEvent {
  runId: string;
  conversationId: string;
  messageId?: string;
  phase: HarnessPhase;
  detail?: string | null;
}

export interface HarnessReasoningEvent {
  runId: string;
  conversationId: string;
  messageId: string;
  delta: string;
}

export interface HarnessDeltaEvent {
  runId: string;
  conversationId: string;
  messageId: string;
  delta: string;
}

export interface HarnessDoneEvent {
  runId: string;
  conversationId: string;
  messageId: string;
  usage?: TokenUsage | null;
  balanceUsd?: number | null;
  budget?: TokenBudget | null;
  reasoningDurationMs?: number | null;
}

export interface HarnessErrorEvent {
  runId: string;
  conversationId: string;
  messageId?: string | null;
  message: string;
  error?: string;
  retryAttempt?: number | null;
  terminal?: boolean;
}

export interface HitlApprovalResolvedEvent {
  requestId: string;
  approved: boolean;
  note?: string | null;
}

export interface ArtifactPreview {
  id: string;
  title: string;
  language: string;
  code: string;
  messageId?: string;
}

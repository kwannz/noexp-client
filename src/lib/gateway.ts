import type {
  Attachment,
  GlobalConfig,
  MessageNode,
  ModelSpec,
  ScenarioPreset,
} from "@/types/ipc";
import { estimateTokens } from "@/lib/utils";
import {
  synthesizeModelSpec as synthesizeUnifiedModelSpec,
  type RawGatewayModelItem,
} from "@/lib/models";

const ANTHROPIC_VERSION = "2023-06-01";
const OPEN_THINK_TAG = "<think>";
const CLOSE_THINK_TAG = "</think>";

export const DEFAULT_SYSTEM_PROTOCOL =
  "You are Prism AI Workspace, a precise, helpful AI assistant. " +
  "Follow user instructions carefully, respect context constraints, keep responses clear and well-structured, " +
  "and use fenced code blocks with explicit language tags (such as ```html, ```tsx, or ```svg) when outputting code or interactive live preview artifacts. " +
  "When asked for an interactive visual, 3D WebGL/Three.js scene, or web app, produce a complete, self-contained HTML document inside a single ```html fenced code block so it renders immediately in the Live Studio.";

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

export function isClaudeModel(modelId: string): boolean {
  return modelId.toLowerCase().includes("claude");
}

/**
 * Routes to native Anthropic `/v1/messages` (`x-api-key`) only when `gatewayBaseUrl`
 * explicitly targets Anthropic (`anthropic`) or ends with `/messages`.
 * OpenAI-compatible aggregation gateways route all models via `/v1/chat/completions`.
 */
export function shouldUseNativeClaudeApi(
  gatewayBaseUrl: string,
  modelId: string,
): boolean {
  const base = gatewayBaseUrl.trim().replace(/\/+$/, "").toLowerCase();
  if (base.endsWith("/messages")) return true;
  if (base.includes("anthropic")) return isClaudeModel(modelId);
  return false;
}

export function resolveOpenAiChatUrl(baseUrl: string): string {
  const base = baseUrl.trim().replace(/\/+$/, "");
  if (base.endsWith("/chat/completions")) return base;
  if (base.endsWith("/v1")) return `${base}/chat/completions`;
  return `${base}/v1/chat/completions`;
}

export function resolveClaudeMessagesUrl(baseUrl: string): string {
  const base = baseUrl.trim().replace(/\/+$/, "");
  if (base.endsWith("/messages")) return base;
  if (base.endsWith("/v1")) return `${base}/messages`;
  return `${base}/v1/messages`;
}

export function resolveModelsUrl(baseUrl: string): string {
  const base = baseUrl.trim().replace(/\/+$/, "");
  if (base.endsWith("/models")) return base;
  if (base.endsWith("/chat/completions")) {
    return `${base.slice(0, -"/chat/completions".length)}/models`;
  }
  if (base.endsWith("/messages")) {
    return `${base.slice(0, -"/messages".length)}/models`;
  }
  if (base.endsWith("/v1")) return `${base}/models`;
  return `${base}/v1/models`;
}

export function isStreamOptionsRejection(status: number, body: string): boolean {
  if (status !== 400 && status !== 422) return false;
  const msg = body.toLowerCase();
  return (
    msg.includes("stream_options") ||
    msg.includes("include_usage") ||
    msg.includes("unknown field") ||
    msg.includes("extra_forbidden") ||
    msg.includes("unrecognized")
  );
}

function isAnthropicThinkingRejection(status: number, body: string): boolean {
  if (status !== 400 && status !== 422) return false;
  const msg = body.toLowerCase();
  return (
    msg.includes("thinking") ||
    msg.includes("budget_tokens") ||
    msg.includes("extended thinking")
  );
}

function assertValidGatewayBaseUrl(baseUrl: string): void {
  let parsed: URL;
  try {
    parsed = new URL(baseUrl);
  } catch {
    throw new Error(`Invalid Gateway URL: "${baseUrl}". Use http:// or https://.`);
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    throw new Error(
      `Unsupported Gateway URL protocol "${parsed.protocol}". Use http:// or https://.`,
    );
  }
}

function createLinkedTimeoutSignal(
  upstreamSignal: AbortSignal | undefined,
  timeoutMs: number,
): { signal: AbortSignal; cleanup: () => void } {
  const controller = new AbortController();
  const onUpstreamAbort = () => controller.abort(upstreamSignal?.reason);
  if (upstreamSignal) {
    if (upstreamSignal.aborted) {
      controller.abort(upstreamSignal.reason);
    } else {
      upstreamSignal.addEventListener("abort", onUpstreamAbort, { once: true });
    }
  }
  const timer = setTimeout(() => {
    controller.abort(new Error(`Gateway request timed out after ${Math.round(timeoutMs / 1000)}s`));
  }, timeoutMs);

  return {
    signal: controller.signal,
    cleanup: () => {
      clearTimeout(timer);
      upstreamSignal?.removeEventListener("abort", onUpstreamAbort);
    },
  };
}

function safeParseJson<T>(rawText: string, context: string): T {
  try {
    return JSON.parse(rawText) as T;
  } catch {
    const snippet = rawText.trim().slice(0, 120).replace(/\s+/g, " ");
    throw new Error(
      snippet
        ? `${context} returned invalid JSON: ${snippet}`
        : `${context} returned an empty or invalid JSON response.`,
    );
  }
}

function isCompleteSseDataPayload(buf: string): boolean {
  const trimmed = buf.trim();
  if (!trimmed) return false;
  if (trimmed === "[DONE]") return true;
  try {
    JSON.parse(trimmed);
    return true;
  } catch {
    return false;
  }
}

/**
 * WHATWG-compliant SSE line/event framer supporting:
 * - Arbitrary UTF-8 chunk boundaries & CRLF/LF line endings
 * - Multi-line `data:` events joined with `\n` and dispatched at blank lines
 * - Non-compliant single-line JSON `data:` streams without separating blank lines
 * - Raw non-SSE text capture for HTTP 200 plain-text JSON fallback
 */
function createSseStreamParser(onDataEvent: (rawData: string) => void) {
  let lineBuffer = "";
  let dataLines: string[] = [];
  let sawSseData = false;
  let nonSseBuffer = "";

  const flushEvent = () => {
    if (dataLines.length === 0) return;
    const joined = dataLines.join("\n");
    dataLines = [];
    sawSseData = true;
    onDataEvent(joined);
  };

  const handleLine = (rawLine: string) => {
    const line = rawLine.endsWith("\r") ? rawLine.slice(0, -1) : rawLine;
    if (line === "") {
      flushEvent();
      return;
    }
    if (line.startsWith(":")) {
      // SSE comment / keep-alive ping
      return;
    }
    if (line.startsWith("data:")) {
      const value = line.startsWith("data: ") ? line.slice(6) : line.slice(5);
      // Handle non-compliant gateways that emit back-to-back `data: {...}` lines with no blank line
      if (dataLines.length > 0 && isCompleteSseDataPayload(dataLines.join("\n"))) {
        flushEvent();
      }
      dataLines.push(value);
      return;
    }
    if (
      line.startsWith("event:") ||
      line.startsWith("id:") ||
      line.startsWith("retry:")
    ) {
      return;
    }
    if (!sawSseData && dataLines.length === 0 && line.trim()) {
      if (nonSseBuffer.length < 32_000) {
        nonSseBuffer += line + "\n";
      }
    }
  };

  return {
    push(text: string) {
      if (!text) return;
      lineBuffer += text;
      const lines = lineBuffer.split("\n");
      lineBuffer = lines.pop() ?? "";
      for (const line of lines) {
        handleLine(line);
      }
    },
    finish() {
      if (lineBuffer.length > 0) {
        handleLine(lineBuffer);
        lineBuffer = "";
      }
      flushEvent();
    },
    get sawSseData() {
      return sawSseData;
    },
    get nonSseBuffer() {
      return nonSseBuffer;
    },
  };
}

/**
 * Incremental state-machine parser separating inline `<think>...</think>` blocks
 * from user-facing output across arbitrary SSE chunk boundaries.
 */
export class ThinkStreamParser {
  private inThink = false;
  private carry = "";

  push(chunk: string): { reasoning: string; content: string } {
    let buf = this.carry + chunk;
    this.carry = "";
    let reasoning = "";
    let content = "";

    while (buf.length > 0) {
      if (this.inThink) {
        const closeIdx = buf.indexOf(CLOSE_THINK_TAG);
        if (closeIdx !== -1) {
          reasoning += buf.slice(0, closeIdx);
          buf = buf.slice(closeIdx + CLOSE_THINK_TAG.length);
          this.inThink = false;
          continue;
        }
        const keep = partialTagSuffixLen(buf, CLOSE_THINK_TAG);
        if (keep > 0) {
          reasoning += buf.slice(0, buf.length - keep);
          this.carry = buf.slice(buf.length - keep);
        } else {
          reasoning += buf;
        }
        break;
      } else {
        const openIdx = buf.indexOf(OPEN_THINK_TAG);
        if (openIdx !== -1) {
          content += buf.slice(0, openIdx);
          buf = buf.slice(openIdx + OPEN_THINK_TAG.length);
          this.inThink = true;
          continue;
        }
        const keep = partialTagSuffixLen(buf, OPEN_THINK_TAG);
        if (keep > 0) {
          content += buf.slice(0, buf.length - keep);
          this.carry = buf.slice(buf.length - keep);
        } else {
          content += buf;
        }
        break;
      }
    }

    return { reasoning, content };
  }

  flush(): { reasoning: string; content: string } {
    if (!this.carry) return { reasoning: "", content: "" };
    const rem = this.carry;
    this.carry = "";
    return this.inThink
      ? { reasoning: rem, content: "" }
      : { reasoning: "", content: rem };
  }
}

function partialTagSuffixLen(haystack: string, tag: string): number {
  const maxCheck = Math.min(haystack.length, tag.length - 1);
  for (let len = maxCheck; len >= 1; len--) {
    if (haystack.endsWith(tag.slice(0, len))) {
      return len;
    }
  }
  return 0;
}

export function synthesizeModelSpec(
  id: string,
  knownModels: ModelSpec[],
  meta?: {
    displayName?: string;
    ownedBy?: string;
    contextWindow?: number;
    pricing?: RawGatewayModelItem["pricing"];
  },
): ModelSpec {
  return synthesizeUnifiedModelSpec(
    {
      id,
      display_name: meta?.displayName,
      owned_by: meta?.ownedBy,
      context_window: meta?.contextWindow,
      pricing: meta?.pricing,
    },
    knownModels,
  );
}

/**
 * Performs HTTP requests to an external LLM gateway through the local Vite
 * `/api/gateway-proxy` middleware when running in browser mode (avoiding CORS),
 * with direct fetch fallback in Node/test or proxy-less environments.
 */
export async function gatewayFetch(
  targetUrl: string,
  init: {
    method: "GET" | "POST";
    headers: Record<string, string>;
    body?: string;
    signal?: AbortSignal;
    proxyEndpoint?: string | null;
  },
): Promise<Response> {
  const useProxy =
    init.proxyEndpoint !== null &&
    typeof window !== "undefined" &&
    (window.location.protocol === "http:" ||
      window.location.protocol === "https:");

  if (useProxy) {
    const proxyUrl = init.proxyEndpoint ?? "/api/gateway-proxy";
    const proxyHeaders: Record<string, string> = {
      ...init.headers,
      "x-prism-target-url": targetUrl,
    };
    const res = await fetch(proxyUrl, {
      method: init.method,
      headers: proxyHeaders,
      body: init.body,
      signal: init.signal,
    });
    // Only fall back to direct fetch if the static host doesn't mount the Vite proxy (404 HTML)
    if (
      res.status === 404 &&
      (res.headers.get("content-type") ?? "").includes("text/html")
    ) {
      void res.body?.cancel().catch(() => {});
      return fetch(targetUrl, {
        method: init.method,
        headers: init.headers,
        body: init.body,
        signal: init.signal,
      });
    }
    return res;
  }

  return fetch(targetUrl, {
    method: init.method,
    headers: init.headers,
    body: init.body,
    signal: init.signal,
  });
}

function extractGatewayErrorDetail(body: string): string {
  try {
    const parsed = JSON.parse(body) as {
      error?: { message?: string; type?: string; code?: string | number } | string;
      message?: string;
      detail?: string;
    };
    if (typeof parsed.error === "string" && parsed.error.trim()) {
      return parsed.error.trim();
    }
    if (parsed.error && typeof parsed.error === "object") {
      if (typeof parsed.error.message === "string" && parsed.error.message.trim()) {
        return parsed.error.message.trim();
      }
      const fallback = [parsed.error.type, parsed.error.code]
        .filter((v) => v !== undefined && v !== null && String(v).trim() !== "")
        .join(" / ");
      if (fallback) return fallback;
    }
    if (typeof parsed.message === "string" && parsed.message.trim()) {
      return parsed.message.trim();
    }
    if (typeof parsed.detail === "string" && parsed.detail.trim()) {
      return parsed.detail.trim();
    }
  } catch {
    // plain text body
  }
  return body.trim().slice(0, 240);
}

export async function fetchGatewayModels(
  config: GlobalConfig,
  knownModels: ModelSpec[],
  options?: { signal?: AbortSignal; proxyEndpoint?: string | null },
): Promise<{ models: ModelSpec[]; latencyMs: number }> {
  const baseUrl = config.gatewayBaseUrl.trim();
  const apiKey = config.apiKey.trim();
  if (!baseUrl) {
    throw new Error("Gateway URL cannot be empty.");
  }
  assertValidGatewayBaseUrl(baseUrl);
  if (!apiKey && !isLocalGatewayUrl(baseUrl)) {
    throw new Error("API Key must be configured before syncing gateway models.");
  }

  const url = resolveModelsUrl(baseUrl);
  const headers: Record<string, string> = {
    Accept: "application/json",
  };
  if (apiKey) {
    if (baseUrl.toLowerCase().includes("anthropic")) {
      headers["x-api-key"] = apiKey;
      headers["anthropic-version"] = ANTHROPIC_VERSION;
    } else {
      headers["Authorization"] = `Bearer ${apiKey}`;
    }
  }

  const { signal, cleanup } = createLinkedTimeoutSignal(options?.signal, 15_000);
  const start = Date.now();
  let res: Response;
  try {
    res = await gatewayFetch(url, {
      method: "GET",
      headers,
      signal,
      proxyEndpoint: options?.proxyEndpoint,
    });
  } finally {
    cleanup();
  }
  const latencyMs = Math.max(1, Date.now() - start);

  if (!res.ok) {
    const text = await res.text().catch(() => "");
    const detail = extractGatewayErrorDetail(text);
    throw new Error(
      detail
        ? `Gateway /v1/models returned HTTP ${res.status}: ${detail}`
        : `Gateway /v1/models returned HTTP ${res.status}`,
    );
  }

  const rawBody = await res.text();
  const payload = safeParseJson<{
    data?: Array<RawGatewayModelItem | string>;
    models?: Array<RawGatewayModelItem | string>;
  }>(rawBody, "Gateway /v1/models");
  const rawItems = payload.data ?? payload.models;
  if (!Array.isArray(rawItems)) {
    throw new Error("Gateway /v1/models response missing 'data' array.");
  }

  const seen = new Set<string>();
  const specs: ModelSpec[] = [];
  for (const item of rawItems) {
    const rawId = typeof item === "string" ? item : item?.id;
    if (typeof rawId !== "string") continue;
    const id = rawId.trim();
    if (!id || seen.has(id)) continue;
    seen.add(id);
    const meta =
      typeof item === "string"
        ? undefined
        : {
            displayName: item.display_name ?? item.displayName ?? item.name,
            ownedBy: item.owned_by ?? item.provider,
            contextWindow:
              item.context_window ?? item.context_length ?? item.max_model_len,
            pricing: item.pricing,
          };
    specs.push(synthesizeModelSpec(id, knownModels, meta));
  }

  if (specs.length === 0) {
    throw new Error("Gateway /v1/models returned an empty model list.");
  }

  return { models: specs, latencyMs };
}

function decodeTextAttachment(att: Attachment): string | null {
  if (att.kind === "image") return null;
  const raw = att.dataUrlOrPath;
  if (!raw) return null;
  if (raw.startsWith("data:")) {
    const comma = raw.indexOf(",");
    if (comma === -1) return null;
    const meta = raw.slice(5, comma);
    const payload = raw.slice(comma + 1);
    try {
      if (meta.includes(";base64")) {
        const binary = atob(payload);
        const bytes = Uint8Array.from(binary, (c) => c.charCodeAt(0));
        return new TextDecoder().decode(bytes).slice(0, 32_000);
      }
      return decodeURIComponent(payload).slice(0, 32_000);
    } catch {
      return null;
    }
  }
  return raw.slice(0, 32_000);
}

function formatUserTextWithFiles(content: string, attachments: Attachment[]): string {
  const fileSections: string[] = [];
  for (const att of attachments) {
    if (att.kind === "file") {
      const decoded = decodeTextAttachment(att);
      if (decoded !== null) {
        fileSections.push(
          `\n\n[Attached File: ${att.name}]\n\`\`\`\n${decoded}\n\`\`\``,
        );
      } else {
        fileSections.push(`\n\n[Attached File: ${att.name} (${att.sizeBytes} bytes)]`);
      }
    }
  }
  return `${content}${fileSections.join("")}`;
}

export function buildSystemPrompt(params: {
  globalUserRules: string;
  preset: ScenarioPreset | null;
  rollingSummary: string | null;
}): string {
  const parts: string[] = [DEFAULT_SYSTEM_PROTOCOL];
  if (params.globalUserRules.trim()) {
    parts.push(`## User Custom Instructions\n${params.globalUserRules.trim()}`);
  }
  if (params.preset?.systemPrompt.trim()) {
    parts.push(
      `## Active Preset (${params.preset.title})\n${params.preset.systemPrompt.trim()}`,
    );
  }
  if (params.rollingSummary?.trim()) {
    parts.push(
      `## Rolling Conversation Summary\n${params.rollingSummary.trim()}`,
    );
  }
  return parts.join("\n\n");
}

function buildOpenAiMessages(
  systemPrompt: string,
  historyNodes: MessageNode[],
): Array<Record<string, unknown>> {
  const msgs: Array<Record<string, unknown>> = [
    { role: "system", content: systemPrompt },
  ];

  for (const node of historyNodes) {
    if (node.mutedFromContext) continue;
    if (node.role !== "user" && node.role !== "assistant") continue;

    if (node.role === "user") {
      const textContent = formatUserTextWithFiles(node.content, node.attachments);
      const imageAtts = node.attachments.filter(
        (a) => a.kind === "image" && a.dataUrlOrPath.startsWith("data:"),
      );
      if (imageAtts.length > 0) {
        const parts: Array<Record<string, unknown>> = [];
        if (textContent.trim()) {
          parts.push({ type: "text", text: textContent });
        }
        for (const img of imageAtts) {
          parts.push({
            type: "image_url",
            image_url: { url: img.dataUrlOrPath },
          });
        }
        msgs.push({ role: "user", content: parts });
      } else {
        msgs.push({ role: "user", content: textContent });
      }
    } else if (node.content.trim()) {
      msgs.push({ role: "assistant", content: node.content });
    }
  }

  return msgs;
}

function buildClaudeMessages(
  historyNodes: MessageNode[],
): Array<Record<string, unknown>> {
  const raw: Array<{ role: "user" | "assistant"; blocks: Array<Record<string, unknown>> }> = [];
  for (const node of historyNodes) {
    if (node.mutedFromContext) continue;
    if (node.role !== "user" && node.role !== "assistant") continue;

    if (node.role === "user") {
      const textContent = formatUserTextWithFiles(node.content, node.attachments);
      const imageAtts = node.attachments.filter(
        (a) => a.kind === "image" && a.dataUrlOrPath.startsWith("data:"),
      );
      const blocks: Array<Record<string, unknown>> = [];
      for (const img of imageAtts) {
        const match = /^data:([^;]+);base64,(.+)$/.exec(img.dataUrlOrPath);
        if (match) {
          blocks.push({
            type: "image",
            source: {
              type: "base64",
              media_type: match[1],
              data: match[2],
            },
          });
        }
      }
      if (textContent.trim()) {
        blocks.push({ type: "text", text: textContent });
      }
      if (blocks.length > 0) {
        raw.push({ role: "user", blocks });
      }
    } else if (node.content.trim()) {
      raw.push({
        role: "assistant",
        blocks: [{ type: "text", text: node.content }],
      });
    }
  }

  // Anthropic Messages API requires messages to start with `user` and strictly alternate roles.
  const merged: Array<{ role: "user" | "assistant"; blocks: Array<Record<string, unknown>> }> = [];
  for (const item of raw) {
    if (merged.length === 0 && item.role !== "user") continue;
    const prev = merged[merged.length - 1];
    if (prev && prev.role === item.role) {
      prev.blocks.push(...item.blocks);
    } else {
      merged.push({ role: item.role, blocks: [...item.blocks] });
    }
  }

  return merged.map((m) =>
    m.blocks.length === 1 && m.blocks[0].type === "text"
      ? { role: m.role, content: m.blocks[0].text }
      : { role: m.role, content: m.blocks },
  );
}

export interface StreamGatewayResult {
  content: string;
  reasoning: string;
  promptTokens: number;
  completionTokens: number;
  reasoningDurationMs: number | null;
}

export async function streamGatewayChat(params: {
  config: GlobalConfig;
  modelId: string;
  systemPrompt: string;
  historyNodes: MessageNode[];
  enableThinking: boolean;
  signal: AbortSignal;
  proxyEndpoint?: string | null;
  onReasoning: (delta: string) => void;
  onDelta: (delta: string) => void;
}): Promise<StreamGatewayResult> {
  const { config, modelId, systemPrompt, historyNodes, signal } = params;
  const baseUrl = config.gatewayBaseUrl.trim();
  const apiKey = config.apiKey.trim();

  if (!baseUrl) {
    throw new Error("Gateway URL is not configured. Open Settings to set it.");
  }
  if (!apiKey && !isLocalGatewayUrl(baseUrl)) {
    throw new Error(
      "Gateway API Key is missing. Open Settings (⌘,) to connect your gateway.",
    );
  }

  const useClaude = shouldUseNativeClaudeApi(baseUrl, modelId);
  if (useClaude) {
    return streamAnthropicChat({
      url: resolveClaudeMessagesUrl(baseUrl),
      apiKey,
      modelId,
      systemPrompt,
      historyNodes,
      enableThinking: params.enableThinking,
      signal,
      proxyEndpoint: params.proxyEndpoint,
      onReasoning: params.onReasoning,
      onDelta: params.onDelta,
    });
  }

  return streamOpenAiChat({
    url: resolveOpenAiChatUrl(baseUrl),
    apiKey,
    modelId,
    systemPrompt,
    historyNodes,
    signal,
    proxyEndpoint: params.proxyEndpoint,
    onReasoning: params.onReasoning,
    onDelta: params.onDelta,
  });
}

async function streamOpenAiChat(params: {
  url: string;
  apiKey: string;
  modelId: string;
  systemPrompt: string;
  historyNodes: MessageNode[];
  signal: AbortSignal;
  proxyEndpoint?: string | null;
  onReasoning: (delta: string) => void;
  onDelta: (delta: string) => void;
}): Promise<StreamGatewayResult> {
  const messages = buildOpenAiMessages(params.systemPrompt, params.historyNodes);
  const headers: Record<string, string> = {
    "Content-Type": "application/json",
    Accept: "text/event-stream, application/json",
  };
  if (params.apiKey) {
    headers["Authorization"] = `Bearer ${params.apiKey}`;
  }

  const makeBody = (includeStreamOptions: boolean) =>
    JSON.stringify({
      model: params.modelId,
      messages,
      stream: true,
      ...(includeStreamOptions
        ? { stream_options: { include_usage: true } }
        : {}),
    });

  let res = await gatewayFetch(params.url, {
    method: "POST",
    headers,
    body: makeBody(true),
    signal: params.signal,
    proxyEndpoint: params.proxyEndpoint,
  });

  if (!res.ok) {
    const errText = await res.text().catch(() => "");
    if (isStreamOptionsRejection(res.status, errText)) {
      res = await gatewayFetch(params.url, {
        method: "POST",
        headers,
        body: makeBody(false),
        signal: params.signal,
        proxyEndpoint: params.proxyEndpoint,
      });
      if (!res.ok) {
        const retryErr = await res.text().catch(() => "");
        const detail = extractGatewayErrorDetail(retryErr);
        throw new Error(
          detail
            ? `Gateway HTTP ${res.status}: ${detail}`
            : `Gateway HTTP ${res.status}`,
        );
      }
    } else {
      const detail = extractGatewayErrorDetail(errText);
      throw new Error(
        detail
          ? `Gateway HTTP ${res.status}: ${detail}`
          : `Gateway HTTP ${res.status}`,
      );
    }
  }

  const contentType = (res.headers.get("content-type") ?? "").toLowerCase();
  const parser = new ThinkStreamParser();
  let fullContent = "";
  let fullReasoning = "";
  let promptTokens = 0;
  let completionTokens = 0;
  let reasoningStartMs: number | null = null;
  let reasoningEndMs: number | null = null;

  const emitReasoning = (delta: string) => {
    if (!delta) return;
    if (reasoningStartMs === null) reasoningStartMs = Date.now();
    reasoningEndMs = Date.now();
    fullReasoning += delta;
    params.onReasoning(delta);
  };

  const emitContent = (delta: string) => {
    if (!delta) return;
    fullContent += delta;
    params.onDelta(delta);
  };

  // Non-streaming JSON fallback if gateway ignores stream: true (or returns HTTP 200 error JSON)
  if (contentType.includes("application/json") && !contentType.includes("event-stream")) {
    const rawText = await res.text();
    const json = JSON.parse(rawText) as {
      error?: { message?: string } | string;
      choices?: Array<{
        message?: {
          content?: string;
          reasoning_content?: string;
          reasoning?: string;
        };
      }>;
      usage?: { prompt_tokens?: number; completion_tokens?: number };
    };
    if (json.error) {
      const detail = extractGatewayErrorDetail(rawText);
      throw new Error(detail ? `Gateway error: ${detail}` : "Gateway returned an error payload.");
    }
    const msg = json.choices?.[0]?.message;
    if (msg?.reasoning_content) emitReasoning(msg.reasoning_content);
    else if (msg?.reasoning) emitReasoning(msg.reasoning);
    if (msg?.content) {
      const parsed = parser.push(msg.content);
      const tail = parser.flush();
      emitReasoning(parsed.reasoning + tail.reasoning);
      emitContent(parsed.content + tail.content);
    }
    promptTokens = json.usage?.prompt_tokens ?? estimateTokens(JSON.stringify(messages));
    completionTokens =
      json.usage?.completion_tokens ??
      estimateTokens(fullContent) + estimateTokens(fullReasoning);
    return {
      content: fullContent,
      reasoning: fullReasoning,
      promptTokens,
      completionTokens,
      reasoningDurationMs:
        reasoningStartMs !== null && reasoningEndMs !== null
          ? Math.max(100, reasoningEndMs - reasoningStartMs)
          : null,
    };
  }

  if (!res.body) {
    throw new Error("Gateway returned an empty response stream.");
  }

  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let lineBuffer = "";
  let sawSseData = false;
  let nonSseBuffer = "";

  const processDataLine = (rawData: string) => {
    const trimmed = rawData.trim();
    if (!trimmed || trimmed === "[DONE]") return;
    sawSseData = true;
    let payload: Record<string, unknown>;
    try {
      payload = JSON.parse(trimmed) as Record<string, unknown>;
    } catch {
      return;
    }

    if (payload.error) {
      const detail = extractGatewayErrorDetail(trimmed);
      throw new Error(detail ? `Gateway error: ${detail}` : "Gateway returned a stream error.");
    }

    const usage = payload.usage as
      | { prompt_tokens?: number; completion_tokens?: number }
      | undefined;
    if (usage) {
      if (typeof usage.prompt_tokens === "number") {
        promptTokens = usage.prompt_tokens;
      }
      if (typeof usage.completion_tokens === "number") {
        completionTokens = usage.completion_tokens;
      }
    }

    const choices = payload.choices as
      | Array<{
          delta?: {
            content?: string | null;
            reasoning_content?: string | null;
            reasoning?: string | null;
            thinking?: string | null;
          };
          message?: {
            content?: string | null;
            reasoning_content?: string | null;
          };
        }>
      | undefined;
    const choice = choices?.[0];
    const delta = choice?.delta ?? choice?.message;
    if (!delta) return;

    const explicitReasoning =
      delta.reasoning_content ??
      ("reasoning" in delta ? delta.reasoning : null) ??
      ("thinking" in delta ? delta.thinking : null);
    if (typeof explicitReasoning === "string" && explicitReasoning.length > 0) {
      emitReasoning(explicitReasoning);
    }

    if (typeof delta.content === "string" && delta.content.length > 0) {
      const split = parser.push(delta.content);
      emitReasoning(split.reasoning);
      emitContent(split.content);
    }
  };

  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      lineBuffer += decoder.decode(value, { stream: true });
      const lines = lineBuffer.split(/\r?\n/);
      lineBuffer = lines.pop() ?? "";
      for (const line of lines) {
        if (line.startsWith("data:")) {
          processDataLine(line.slice(5));
        } else if (!sawSseData && line.trim() && !line.startsWith(":") && !line.startsWith("event:")) {
          if (nonSseBuffer.length < 32_000) nonSseBuffer += line + "\n";
        }
      }
    }
    lineBuffer += decoder.decode();
    if (lineBuffer.startsWith("data:")) {
      processDataLine(lineBuffer.slice(5));
    } else if (!sawSseData && lineBuffer.trim()) {
      if (nonSseBuffer.length < 32_000) nonSseBuffer += lineBuffer;
    }
  } finally {
    reader.releaseLock();
  }

  // Handle gateways that return HTTP 200 raw JSON without `content-type: application/json`
  if (!sawSseData && nonSseBuffer.trim().startsWith("{")) {
    try {
      const rawJson = JSON.parse(nonSseBuffer.trim()) as {
        error?: { message?: string } | string;
        choices?: Array<{
          message?: {
            content?: string;
            reasoning_content?: string;
            reasoning?: string;
          };
        }>;
        usage?: { prompt_tokens?: number; completion_tokens?: number };
      };
      if (rawJson.error) {
        const detail = extractGatewayErrorDetail(nonSseBuffer.trim());
        throw new Error(detail ? `Gateway error: ${detail}` : "Gateway returned an error payload.");
      }
      const msg = rawJson.choices?.[0]?.message;
      if (msg?.reasoning_content) emitReasoning(msg.reasoning_content);
      else if (msg?.reasoning) emitReasoning(msg.reasoning);
      if (msg?.content) {
        const split = parser.push(msg.content);
        emitReasoning(split.reasoning);
        emitContent(split.content);
      }
      if (rawJson.usage?.prompt_tokens) promptTokens = rawJson.usage.prompt_tokens;
      if (rawJson.usage?.completion_tokens) completionTokens = rawJson.usage.completion_tokens;
    } catch (err) {
      if (err instanceof Error && err.message.startsWith("Gateway error:")) {
        throw err;
      }
    }
  }

  const flushed = parser.flush();
  emitReasoning(flushed.reasoning);
  emitContent(flushed.content);

  if (promptTokens === 0) {
    promptTokens = estimateTokens(JSON.stringify(messages));
  }
  if (completionTokens === 0) {
    completionTokens = estimateTokens(fullContent) + estimateTokens(fullReasoning);
  }

  return {
    content: fullContent,
    reasoning: fullReasoning,
    promptTokens,
    completionTokens,
    reasoningDurationMs:
      reasoningStartMs !== null && reasoningEndMs !== null
        ? Math.max(100, reasoningEndMs - reasoningStartMs)
        : null,
  };
}

async function streamAnthropicChat(params: {
  url: string;
  apiKey: string;
  modelId: string;
  systemPrompt: string;
  historyNodes: MessageNode[];
  enableThinking: boolean;
  signal: AbortSignal;
  proxyEndpoint?: string | null;
  onReasoning: (delta: string) => void;
  onDelta: (delta: string) => void;
}): Promise<StreamGatewayResult> {
  const messages = buildClaudeMessages(params.historyNodes);
  const headers: Record<string, string> = {
    "Content-Type": "application/json",
    Accept: "text/event-stream, application/json",
    "anthropic-version": ANTHROPIC_VERSION,
  };
  if (params.apiKey) {
    headers["x-api-key"] = params.apiKey;
  }

  const body: Record<string, unknown> = {
    model: params.modelId,
    max_tokens: 8192,
    system: params.systemPrompt,
    messages,
    stream: true,
  };
  if (params.enableThinking) {
    body.thinking = { type: "enabled", budget_tokens: 4096 };
  }

  const res = await gatewayFetch(params.url, {
    method: "POST",
    headers,
    body: JSON.stringify(body),
    signal: params.signal,
    proxyEndpoint: params.proxyEndpoint,
  });

  if (!res.ok) {
    const errText = await res.text().catch(() => "");
    const detail = extractGatewayErrorDetail(errText);
    throw new Error(
      detail
        ? `Anthropic Gateway HTTP ${res.status}: ${detail}`
        : `Anthropic Gateway HTTP ${res.status}`,
    );
  }

  let fullContent = "";
  let fullReasoning = "";
  let promptTokens = 0;
  let completionTokens = 0;
  let reasoningStartMs: number | null = null;
  let reasoningEndMs: number | null = null;

  const emitReasoning = (delta: string) => {
    if (!delta) return;
    if (reasoningStartMs === null) reasoningStartMs = Date.now();
    reasoningEndMs = Date.now();
    fullReasoning += delta;
    params.onReasoning(delta);
  };

  const emitContent = (delta: string) => {
    if (!delta) return;
    fullContent += delta;
    params.onDelta(delta);
  };

  const contentType = (res.headers.get("content-type") ?? "").toLowerCase();
  if (contentType.includes("application/json") && !contentType.includes("event-stream")) {
    const rawText = await res.text();
    const json = JSON.parse(rawText) as {
      type?: string;
      error?: { message?: string } | string;
      content?: Array<{ type?: string; text?: string; thinking?: string }>;
      usage?: { input_tokens?: number; output_tokens?: number };
    };
    if (json.type === "error" || json.error) {
      const detail = extractGatewayErrorDetail(rawText);
      throw new Error(detail ? `Anthropic error: ${detail}` : "Anthropic returned an error payload.");
    }
    for (const block of json.content ?? []) {
      if (block.type === "thinking" && block.thinking) emitReasoning(block.thinking);
      else if (block.type === "text" && block.text) emitContent(block.text);
    }
    promptTokens = json.usage?.input_tokens ?? estimateTokens(JSON.stringify(messages));
    completionTokens =
      json.usage?.output_tokens ??
      estimateTokens(fullContent) + estimateTokens(fullReasoning);
    return {
      content: fullContent,
      reasoning: fullReasoning,
      promptTokens,
      completionTokens,
      reasoningDurationMs:
        reasoningStartMs !== null && reasoningEndMs !== null
          ? Math.max(100, reasoningEndMs - reasoningStartMs)
          : null,
    };
  }

  if (!res.body) {
    throw new Error("Anthropic gateway returned an empty stream.");
  }

  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  let lineBuffer = "";

  const processData = (rawData: string) => {
    const trimmed = rawData.trim();
    if (!trimmed || trimmed === "[DONE]") return;
    let payload: Record<string, unknown>;
    try {
      payload = JSON.parse(trimmed) as Record<string, unknown>;
    } catch {
      return;
    }

    const type = payload.type;
    if (type === "error" || payload.error) {
      const detail = extractGatewayErrorDetail(trimmed);
      throw new Error(detail ? `Anthropic error: ${detail}` : "Anthropic stream returned an error.");
    }
    if (type === "message_start") {
      const msg = payload.message as { usage?: { input_tokens?: number } } | undefined;
      if (typeof msg?.usage?.input_tokens === "number") {
        promptTokens = msg.usage.input_tokens;
      }
    } else if (type === "message_delta") {
      const usage = payload.usage as { output_tokens?: number } | undefined;
      if (typeof usage?.output_tokens === "number") {
        completionTokens = usage.output_tokens;
      }
    } else if (type === "content_block_delta") {
      const delta = payload.delta as {
        type?: string;
        text?: string;
        thinking?: string;
      } | undefined;
      if (delta?.type === "thinking_delta" && delta.thinking) {
        emitReasoning(delta.thinking);
      } else if (delta?.type === "text_delta" && delta.text) {
        emitContent(delta.text);
      }
    }
  };

  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      lineBuffer += decoder.decode(value, { stream: true });
      const lines = lineBuffer.split(/\r?\n/);
      lineBuffer = lines.pop() ?? "";
      for (const line of lines) {
        if (line.startsWith("data:")) {
          processData(line.slice(5));
        }
      }
    }
    lineBuffer += decoder.decode();
    if (lineBuffer.startsWith("data:")) {
      processData(lineBuffer.slice(5));
    }
  } finally {
    reader.releaseLock();
  }

  if (promptTokens === 0) {
    promptTokens = estimateTokens(JSON.stringify(messages));
  }
  if (completionTokens === 0) {
    completionTokens = estimateTokens(fullContent) + estimateTokens(fullReasoning);
  }

  return {
    content: fullContent,
    reasoning: fullReasoning,
    promptTokens,
    completionTokens,
    reasoningDurationMs:
      reasoningStartMs !== null && reasoningEndMs !== null
        ? Math.max(100, reasoningEndMs - reasoningStartMs)
        : null,
  };
}

export async function enhancePromptViaGateway(params: {
  config: GlobalConfig;
  rawPrompt: string;
  preset: ScenarioPreset | null;
  proxyEndpoint?: string | null;
}): Promise<{ enhancedPrompt: string; usedGateway: boolean }> {
  const { config, rawPrompt, preset } = params;
  const clean = rawPrompt.trim();
  const baseUrl = config.gatewayBaseUrl.trim();
  const apiKey = config.apiKey.trim();

  if (baseUrl && (apiKey || isLocalGatewayUrl(baseUrl))) {
    try {
      const useClaude = shouldUseNativeClaudeApi(baseUrl, config.defaultModel);
      const sysInstruction =
        "Rewrite the user's prompt into a crystal-clear, structured, actionable prompt preserving exact intent and language. Return ONLY the improved prompt text with no preamble or commentary.";
      const userText = preset
        ? `Preset focus: ${preset.title} (${preset.subtitle})\n\nDraft prompt:\n${clean}`
        : clean;

      const headers: Record<string, string> = {
        "Content-Type": "application/json",
        Accept: "application/json",
      };
      let url: string;
      let body: string;

      if (useClaude) {
        url = resolveClaudeMessagesUrl(baseUrl);
        if (apiKey) headers["x-api-key"] = apiKey;
        headers["anthropic-version"] = ANTHROPIC_VERSION;
        body = JSON.stringify({
          model: config.defaultModel,
          max_tokens: 1024,
          system: sysInstruction,
          messages: [{ role: "user", content: userText }],
          stream: false,
        });
      } else {
        url = resolveOpenAiChatUrl(baseUrl);
        if (apiKey) headers["Authorization"] = `Bearer ${apiKey}`;
        body = JSON.stringify({
          model: config.defaultModel,
          messages: [
            { role: "system", content: sysInstruction },
            { role: "user", content: userText },
          ],
          stream: false,
        });
      }

      const res = await gatewayFetch(url, {
        method: "POST",
        headers,
        body,
        proxyEndpoint: params.proxyEndpoint,
      });

      if (res.ok) {
        const json = (await res.json()) as {
          choices?: Array<{ message?: { content?: string } }>;
          content?: Array<{ type?: string; text?: string }>;
        };
        const enhanced = useClaude
          ? json.content?.find((b) => b.type === "text")?.text?.trim()
          : json.choices?.[0]?.message?.content?.trim();
        if (enhanced) {
          return { enhancedPrompt: enhanced, usedGateway: true };
        }
      }
    } catch {
      // fall back to deterministic local structuring
    }
  }

  const fallback = [
    `## Objective`,
    clean,
    ``,
    `## Constraints & Quality Bar`,
    preset
      ? `- Apply the **${preset.title}** lens: ${preset.subtitle}.`
      : `- Keep the solution minimal, strongly typed, and directly actionable.`,
    `- Surface edge cases, explicit failure modes, and verifiable examples.`,
    `- Present structured output with concise headings and self-contained runnable code where helpful.`,
  ].join("\n");

  return { enhancedPrompt: fallback, usedGateway: false };
}

/**
 * 职责：noexp 内置第一方 `pi` v1.8.0 扩展入口，基于 `ctx.ui.editor` 实现零环回端口的 `__noexp_bridge_v1__` 双向协议桥接。
 * 边界与依赖：运行于 `pi` 子进程内，仅依赖 Node.js 标准库与同目录 `./tools.ts`，零外部运行时包依赖、零读写 `process.env` 密钥。
 * 核心不变量/约束：（1）`tool_call` 与 `user_bash` 严格 fail-closed，任何超时、取消、非法 JSON、异常或缺失 `allow === true` 一律阻断，并内置 `.noexp_secret`/`.noexp_palace_*.secret`/`~/.ssh`（含符号链接）纵深防御；（2）代理 Bearer 令牌仅驻留私有闭包并在 `agent_settled`/中止/异常时立即擦除；（3）上下文召回、压缩通知与 7 个桥接工具无静默截断、零吞错、零假返回。
 */

import { appendWorkspaceInstructions, contextFilePaths } from "./context.ts";
import { lstatSync, readlinkSync, realpathSync } from "node:fs";
import { connect as connectNet, createServer as createNetServer, type Server as NetServer, type Socket as NetSocket } from "node:net";
import { homedir } from "node:os";
import { dirname, isAbsolute, relative, resolve } from "node:path";
import {
  BRIDGED_TOOL_NAMES,
  BRIDGED_TOOL_SPECS,
  type BridgedToolName,
  describeFailureCause,
  extractBridgeErrorMessage,
  isJsonObject,
  isJsonValue,
  isRecord,
  type JsonObject,
  type JsonValue,
  normalizeBridgedToolResult,
  recordDelegatedUsageIfPresent,
  type ToolContentBlock,
  type ToolResult,
} from "./tools.ts";

export { BRIDGED_TOOL_NAMES, type BridgedToolName, isJsonObject, isJsonValue, type JsonObject, type JsonValue, type ToolContentBlock, type ToolResult };

export const BRIDGE_PREFIX = "__noexp_bridge_v1__:" as const;
export const BRIDGE_TITLES = {
  beforeToolCall: `${BRIDGE_PREFIX}before_tool_call`,
  getProxyToken: `${BRIDGE_PREFIX}get_proxy_token`,
  recallContext: `${BRIDGE_PREFIX}recall_context`,
  compactionEvent: `${BRIDGE_PREFIX}compaction_event`,
  execTool: `${BRIDGE_PREFIX}exec_tool`,
} as const;

export interface EditorDialogOptions { readonly signal?: AbortSignal; readonly timeout?: number }
export interface ExtensionUIContext {
  editor(title: string, prefill?: string, options?: EditorDialogOptions): Promise<string | undefined>;
  notify?(message: string, notifyType?: "info" | "warning" | "error"): void;
  setStatus?(key: string, text?: string): void;
}

export interface ExtensionContext {
  readonly ui: ExtensionUIContext;
  readonly mode?: string;
  readonly hasUI: boolean;
  readonly cwd: string;
  readonly signal?: AbortSignal;
  readonly sessionManager?: {
    getSessionId?(): string | undefined;
    getSessionFile?(): string | undefined;
  };
  abort?(): void;
}

export interface ToolCallEvent {
  readonly toolCallId: string;
  readonly toolName: string;
  readonly input: Record<string, unknown>;
  readonly parentToolCallId?: string;
}

export interface ToolCallBlockResult {
  readonly block: true;
  readonly reason: string;
  readonly terminate?: boolean;
}

export interface UserBashEvent {
  readonly command: string;
  readonly excludeFromContext?: boolean;
  readonly cwd?: string;
}

export interface UserBashBlockResult {
  readonly result: {
    readonly output: string;
    readonly exitCode: number;
    readonly cancelled: boolean;
    readonly truncated: boolean;
  };
}

export interface BeforeAgentStartEvent {
  readonly messageType: "user" | "custom";
  readonly prompt?: string;
  readonly images?: readonly unknown[];
  readonly message?: unknown;
  readonly systemPrompt: string;
}

export interface BeforeProviderHeadersEvent {
  readonly headers: Record<string, string | null | undefined>;
}

export interface AgentEndEvent {
  readonly messages?: readonly unknown[];
  readonly willRetry?: boolean;
}

export interface AgentSettledEvent {
  readonly aborted: boolean;
}

export interface SessionLifecycleEvent {
  readonly reason?: string;
  readonly targetSessionFile?: string;
  readonly entryId?: string;
}

export interface ContextEvent {
  readonly messages: readonly unknown[];
}

export interface CompactionPreparation {
  readonly messagesToSummarize: readonly unknown[];
  readonly turnPrefixMessages?: readonly unknown[];
  readonly isSplitTurn?: boolean;
  readonly previousSummary?: string;
  readonly fileOps?: unknown;
  readonly tokensBefore: number;
  readonly firstKeptEntryId: string;
  readonly settings?: unknown;
}

export interface SessionBeforeCompactEvent {
  readonly preparation: CompactionPreparation;
  readonly branchEntries?: readonly unknown[];
  readonly customInstructions?: string;
  readonly reason: "manual" | "threshold" | "overflow";
  readonly willRetry: boolean;
  readonly signal?: AbortSignal;
}

export type SessionBeforeCompactResult =
  | { readonly cancel: true }
  | {
      readonly compaction: {
        readonly summary: string;
        readonly firstKeptEntryId: string;
        readonly tokensBefore: number;
        readonly usage?: unknown;
        readonly details?: unknown;
      };
    }
  | undefined;

export interface ToolDefinition {
  readonly name: BridgedToolName;
  readonly label: string;
  readonly description: string;
  readonly promptSnippet: string;
  readonly parameters: JsonObject;
  execute(
    toolCallId: string,
    params: unknown,
    signal: AbortSignal | undefined,
    onUpdate: ((partial: ToolResult) => void) | undefined,
    ctx: ExtensionContext,
  ): Promise<ToolResult>;
}

export interface ExtensionAPI {
  on(event: "session_start" | "session_shutdown", h: (ev: SessionLifecycleEvent, ctx: ExtensionContext) => Promise<void> | void): void;
  on(event: "session_before_switch" | "session_before_fork", h: (ev: SessionLifecycleEvent, ctx: ExtensionContext) => Promise<unknown> | unknown): void;
  on(event: "before_agent_start", h: (ev: BeforeAgentStartEvent, ctx: ExtensionContext) => Promise<unknown> | unknown): void;
  on(event: "before_provider_headers", h: (ev: BeforeProviderHeadersEvent, ctx: ExtensionContext) => void): void;
  on(event: "agent_end", h: (ev: AgentEndEvent, ctx: ExtensionContext) => Promise<void> | void): void;
  on(event: "agent_settled", h: (ev: AgentSettledEvent, ctx: ExtensionContext) => Promise<void> | void): void;
  on(event: "tool_call", h: (ev: ToolCallEvent, ctx: ExtensionContext) => Promise<ToolCallBlockResult | undefined>): void;
  on(event: "user_bash", h: (ev: UserBashEvent, ctx: ExtensionContext) => Promise<UserBashBlockResult | undefined>): void;
  on(event: "context", h: (ev: ContextEvent, ctx: ExtensionContext) => Promise<{ readonly messages: readonly unknown[] } | undefined>): void;
  on(event: "session_before_compact", h: (ev: SessionBeforeCompactEvent, ctx: ExtensionContext) => Promise<SessionBeforeCompactResult>): void;
  registerTool(definition: ToolDefinition): void;
  appendUsage?(entry: JsonObject): void;
  getAllTools?(): readonly { readonly name: string; readonly description?: string; readonly parameters?: unknown }[];
  registerCommand?(
    name: string,
    definition: { readonly description: string; handler(args: string, ctx: ExtensionContext): Promise<void> | void },
  ): void;
}

export interface NoexpExtensionOptions {
  readonly tokenTimeoutMs?: number;
  readonly guardTimeoutMs?: number;
  readonly contextTimeoutMs?: number;
  readonly compactionTimeoutMs?: number;
  readonly toolExecTimeoutMs?: number;
}

const DEFAULT_TIMEOUTS = {
  tokenTimeoutMs: 15_000,
  guardTimeoutMs: 120_000,
  contextTimeoutMs: 15_000,
  compactionTimeoutMs: 120_000,
  toolExecTimeoutMs: 600_000,
} as const satisfies Required<NoexpExtensionOptions>;

type BridgeOutcome =
  | { readonly kind: "ok"; readonly value: JsonObject }
  | {
      readonly kind: "unavailable" | "aborted" | "timeout" | "cancelled" | "invalid_json" | "invalid_payload" | "thrown";
      readonly reason: string;
    };

export type GuardDecision =
  | { readonly kind: "allow"; readonly mutatedInput?: JsonObject }
  | { readonly kind: "block"; readonly reason: string; readonly terminate?: boolean };

function isValidBearerToken(candidate: unknown): candidate is string {
  return typeof candidate === "string" && candidate.length > 0 && candidate.trim() === candidate && !/[\s\r\n\0]/.test(candidate);
}

export interface UdsRelayHandle {
  readonly port: number;
  close(): Promise<void>;
}

export async function startUdsLoopbackRelay(udsPath: string, port: number): Promise<UdsRelayHandle> {
  const peers = new Set<NetSocket>();
  const server: NetServer = createNetServer((client) => {
    const upstream = connectNet({ path: udsPath });
    peers.add(client);
    peers.add(upstream);
    const dropBoth = (): void => { client.destroy(); upstream.destroy(); };
    client.on("close", () => peers.delete(client));
    upstream.on("close", () => peers.delete(upstream));
    client.on("error", dropBoth);
    upstream.on("error", dropBoth);
    client.pipe(upstream);
    upstream.pipe(client);
  });
  await new Promise<void>((resolveListen, rejectListen) => {
    server.once("error", rejectListen);
    server.listen(port, "127.0.0.1", () => { server.removeListener("error", rejectListen); resolveListen(); });
  });
  server.unref();
  const addr = server.address();
  return {
    port: typeof addr === "object" && addr !== null ? addr.port : port,
    close: () => {
      for (const s of peers) s.destroy();
      return new Promise<void>((res) => server.close(() => res()));
    },
  };
}

let activeUdsRelayKey: string | null = null;
let activeUdsRelayPromise: Promise<UdsRelayHandle> | null = null;

async function ensureConfiguredUdsRelay(): Promise<void> {
  const udsPath = process.env.PI_GATEWAY_UDS?.trim();
  const rawPort = process.env.PI_GATEWAY_PORT?.trim();
  if (!udsPath || !rawPort) return;
  const port = Number(rawPort);
  if (!Number.isInteger(port) || port <= 0 || port > 65535) {
    throw new Error(`Invalid PI_GATEWAY_PORT '${rawPort}'`);
  }
  const key = `${port}:${udsPath}`;
  if (activeUdsRelayKey !== key || activeUdsRelayPromise === null) {
    activeUdsRelayKey = key;
    activeUdsRelayPromise = startUdsLoopbackRelay(udsPath, port).catch((err) => {
      activeUdsRelayPromise = null;
      throw err;
    });
  }
  await activeUdsRelayPromise;
}

const PALACE_SECRET_SEGMENT_RE = /^\.noexp_palace_[^/\\]*\.secret$/i;
const SHELL_FORBIDDEN_TOKEN_RE =
  /(?:^|[\s"'`=:(;|&><~/\\])(?:\.noexp_secret|\.noexp_palace_[^\s"'`);|&><]*\.secret|\.ssh)(?:$|[\s"'`):;|&></\\])/i;
const HOME_SSH_ENV_RE = /(?:\$HOME|\$\{HOME\}|%USERPROFILE%|~[A-Za-z0-9._-]*)[/\\]\.ssh(?:$|[/\\\s"'`):;|&><])/i;
const PATH_KEY_RE = /(?:^|_)(?:path|file|dir|directory|cwd|root|target|source|dest|destination)s?$/i;

function findForbiddenInPathText(rawPath: string): string | null {
  const trimmed = rawPath.trim();
  if (trimmed.length === 0) return null;
  if (HOME_SSH_ENV_RE.test(trimmed)) return "~/.ssh";
  for (const seg of trimmed.split(/[/\\]+/)) {
    if (seg.length === 0) continue;
    const lower = seg.toLowerCase();
    if (lower === ".noexp_secret") return ".noexp_secret";
    if (PALACE_SECRET_SEGMENT_RE.test(seg)) return ".noexp_palace_*.secret";
    if (lower === ".ssh") return "~/.ssh";
  }
  return null;
}

function expandLeadingTilde(rawPath: string): string {
  if (rawPath === "~") return homedir();
  if (rawPath.startsWith("~/") || rawPath.startsWith("~\\")) return resolve(homedir(), rawPath.slice(2));
  return rawPath;
}

function tryRealpath(targetPath: string): string | null {
  try {
    return realpathSync(targetPath);
  } catch (fsCause) {
    return fsCause instanceof Error ? null : null;
  }
}

function inspectFilesystemCandidate(candidatePath: string, cwd: string): string | null {
  const direct = findForbiddenInPathText(candidatePath);
  if (direct !== null) return direct;

  const expanded = expandLeadingTilde(candidatePath.trim());
  const expandedHit = findForbiddenInPathText(expanded);
  if (expandedHit !== null) return expandedHit;

  const baseDir = cwd.trim().length > 0 ? cwd : process.cwd();
  const absPath = isAbsolute(expanded) ? expanded : resolve(baseDir, expanded);
  const absHit = findForbiddenInPathText(absPath);
  if (absHit !== null) return absHit;

  try {
    if (lstatSync(absPath).isSymbolicLink()) {
      const linkTarget = readlinkSync(absPath);
      const linkHit = findForbiddenInPathText(linkTarget);
      if (linkHit !== null) return linkHit;
      const resolvedLink = isAbsolute(linkTarget) ? linkTarget : resolve(dirname(absPath), linkTarget);
      const resolvedLinkHit = findForbiddenInPathText(resolvedLink);
      if (resolvedLinkHit !== null) return resolvedLinkHit;
    }
  } catch (statCause) {
    if (!(statCause instanceof Error)) return null;
  }

  const realTarget = tryRealpath(absPath);
  if (realTarget !== null) {
    const realHit = findForbiddenInPathText(realTarget);
    if (realHit !== null) return realHit;
  } else {
    let ancestor = dirname(absPath);
    for (let depth = 0; depth < 16; depth += 1) {
      const ancestorReal = tryRealpath(ancestor);
      if (ancestorReal !== null) {
        const suffix = relative(ancestor, absPath);
        const ancestorHit = findForbiddenInPathText(resolve(ancestorReal, suffix));
        if (ancestorHit !== null) return ancestorHit;
        break;
      }
      const nextAncestor = dirname(ancestor);
      if (nextAncestor === ancestor) break;
      ancestor = nextAncestor;
    }
  }
  return null;
}

function extractShellPathCandidates(command: string, cwd: string): string[] {
  const out: string[] = [];
  const tokenRe = /'([^'\n]{1,512})'|"([^"\n`]{1,512})"|([^\s"'`|&;<>()]{1,512})/g;
  for (const match of command.matchAll(tokenRe)) {
    const raw = (match[1] ?? match[2] ?? match[3] ?? "").trim();
    if (raw.length === 0 || raw.startsWith("-")) continue;
    const eqIdx = raw.indexOf("=");
    const sliced = eqIdx > 0 ? raw.slice(eqIdx + 1) : raw;
    const candidate = sliced.replace(/^(?:\$PWD|\$\{PWD\})(?=[/\\])/i, cwd);
    if (candidate.length > 0) out.push(candidate);
    if (out.length >= 64) break;
  }
  return out;
}

export function findForbiddenSecretAccess(args: {
  readonly toolName: string;
  readonly input: unknown;
  readonly cwd: string;
}): string | null {
  const { toolName, input, cwd } = args;
  if (cwd.trim().length > 0) {
    const cwdHit = inspectFilesystemCandidate(cwd, cwd);
    if (cwdHit !== null) return cwdHit;
  }

  let budget = 256;
  const visit = (node: unknown, keyHint: string, depth: number): string | null => {
    if (depth > 8 || budget <= 0) return null;
    if (typeof node === "string") {
      budget -= 1;
      const directHit = findForbiddenInPathText(node);
      if (directHit !== null) return directHit;
      if (SHELL_FORBIDDEN_TOKEN_RE.test(node) || HOME_SSH_ENV_RE.test(node)) {
        if (/\.noexp_palace_/i.test(node)) return ".noexp_palace_*.secret";
        if (/\.noexp_secret/i.test(node)) return ".noexp_secret";
        return "~/.ssh";
      }
      if (keyHint === "command" || toolName === "bash" || toolName === "user_bash" || toolName === "powershell") {
        for (const token of extractShellPathCandidates(node, cwd)) {
          const tokenHit = inspectFilesystemCandidate(token, cwd);
          if (tokenHit !== null) return tokenHit;
        }
      } else if (PATH_KEY_RE.test(keyHint) || node.length <= 512) {
        const fsHit = inspectFilesystemCandidate(node, cwd);
        if (fsHit !== null) return fsHit;
      }
      return null;
    }
    if (Array.isArray(node)) {
      for (const item of node) {
        const hit = visit(item, keyHint, depth + 1);
        if (hit !== null) return hit;
      }
      return null;
    }
    if (isRecord(node)) {
      for (const [k, v] of Object.entries(node)) {
        const hit = visit(v, k, depth + 1);
        if (hit !== null) return hit;
      }
    }
    return null;
  };
  return visit(input, "", 0);
}

async function callBridge(args: {
  readonly ctx: ExtensionContext;
  readonly title: string;
  readonly payload: JsonObject;
  readonly signal?: AbortSignal;
  readonly timeoutMs: number;
}): Promise<BridgeOutcome> {
  const { ctx, title, payload, signal, timeoutMs } = args;
  if (!ctx.hasUI || typeof ctx.ui?.editor !== "function") {
    return { kind: "unavailable", reason: "noexp stdio UI bridge is unavailable (ctx.hasUI is false)" };
  }
  if (signal?.aborted) {
    return { kind: "aborted", reason: "Operation aborted before bridge request" };
  }

  let prefill: string;
  try {
    prefill = JSON.stringify(payload);
  } catch (serializeCause) {
    return { kind: "invalid_payload", reason: `Failed to serialize bridge payload: ${describeFailureCause(serializeCause)}` };
  }

  const controller = new AbortController();
  let timedOut = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const onOuterAbort = (): void => controller.abort();
  signal?.addEventListener("abort", onOuterAbort, { once: true });

  const timeoutGuard = new Promise<undefined>((resolveTimeout) => {
    timer = setTimeout(() => {
      timedOut = true;
      controller.abort();
      resolveTimeout(undefined);
    }, timeoutMs);
    timer.unref?.();
  });

  let rawResponse: string | undefined;
  try {
    rawResponse = await Promise.race([
      ctx.ui.editor(title, prefill, { signal: controller.signal, timeout: timeoutMs }),
      timeoutGuard,
    ]);
  } catch (bridgeCause) {
    if (timedOut) return { kind: "timeout", reason: `Bridge request '${title}' timed out after ${timeoutMs}ms` };
    if (signal?.aborted) return { kind: "aborted", reason: `Bridge request '${title}' was aborted` };
    return { kind: "thrown", reason: `Bridge request '${title}' threw: ${describeFailureCause(bridgeCause)}` };
  } finally {
    if (timer !== undefined) clearTimeout(timer);
    signal?.removeEventListener("abort", onOuterAbort);
  }

  if (timedOut) return { kind: "timeout", reason: `Bridge request '${title}' timed out after ${timeoutMs}ms` };
  if (signal?.aborted) return { kind: "aborted", reason: `Bridge request '${title}' was aborted` };
  if (rawResponse === undefined) return { kind: "cancelled", reason: `Bridge request '${title}' was cancelled or dismissed` };
  if (typeof rawResponse !== "string" || rawResponse.trim().length === 0) {
    return { kind: "invalid_json", reason: `Bridge request '${title}' returned an empty response` };
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(rawResponse);
  } catch (parseCause) {
    return { kind: "invalid_json", reason: `Bridge request '${title}' returned invalid JSON: ${describeFailureCause(parseCause)}` };
  }
  if (!isJsonObject(parsed)) {
    return { kind: "invalid_payload", reason: `Bridge request '${title}' must return a JSON object` };
  }
  return { kind: "ok", value: parsed };
}

function sessionMeta(ctx: ExtensionContext): { readonly sessionId: string | null; readonly sessionFile: string | null } {
  return {
    sessionId: ctx.sessionManager?.getSessionId?.() ?? null,
    sessionFile: ctx.sessionManager?.getSessionFile?.() ?? null,
  };
}

export async function evaluateToolGuard(args: {
  readonly kind: "tool_call" | "user_bash";
  readonly toolCallId: string | null;
  readonly toolName: string;
  readonly input: unknown;
  readonly command?: string;
  readonly excludeFromContext?: boolean;
  readonly parentToolCallId?: string;
  readonly cwd: string;
  readonly ctx: ExtensionContext;
  readonly timeoutMs: number;
}): Promise<GuardDecision> {
  const { kind, toolCallId, toolName, input, command, excludeFromContext, parentToolCallId, cwd, ctx, timeoutMs } = args;
  if (typeof toolName !== "string" || toolName.trim().length === 0) {
    return { kind: "block", reason: "Blocked by noexp tool guard: missing or invalid toolName" };
  }
  if (!isJsonObject(input)) {
    return { kind: "block", reason: `Blocked by noexp tool guard: tool '${toolName}' input is not a valid JSON object` };
  }

  const forbiddenTarget = findForbiddenSecretAccess({ toolName, input, cwd });
  if (forbiddenTarget !== null) {
    return {
      kind: "block",
      reason: `Blocked by noexp defense-in-depth policy: access to protected credential path (${forbiddenTarget}) is forbidden`,
    };
  }

  const { sessionId, sessionFile } = sessionMeta(ctx);
  const outcome = await callBridge({
    ctx,
    title: BRIDGE_TITLES.beforeToolCall,
    payload: {
      op: "before_tool_call",
      kind,
      toolCallId,
      toolName,
      input,
      cwd,
      sessionId,
      sessionFile,
      ...(parentToolCallId !== undefined ? { parentToolCallId } : {}),
      ...(command !== undefined ? { command } : {}),
      ...(excludeFromContext !== undefined ? { excludeFromContext } : {}),
    },
    signal: ctx.signal,
    timeoutMs,
  });

  switch (outcome.kind) {
    case "unavailable":
    case "aborted":
    case "timeout":
    case "cancelled":
    case "invalid_json":
    case "invalid_payload":
    case "thrown":
      return { kind: "block", reason: `Blocked '${toolName}' (fail-closed): ${outcome.reason}` };
    case "ok": {
      const decision = outcome.value;
      const terminate = typeof decision.terminate === "boolean" ? decision.terminate : undefined;
      if (decision.allow !== true) {
        const reason =
          typeof decision.reason === "string" && decision.reason.trim().length > 0
            ? decision.reason
            : `Blocked '${toolName}' by noexp policy`;
        return { kind: "block", reason, ...(terminate !== undefined ? { terminate } : {}) };
      }
      const rawMutated = decision.mutatedInput ?? decision.mutated_input;
      if (rawMutated !== undefined && rawMutated !== null) {
        if (!isJsonObject(rawMutated)) {
          return { kind: "block", reason: `Blocked '${toolName}' (fail-closed): bridge returned non-object mutatedInput` };
        }
        const mutatedSecretHit = findForbiddenSecretAccess({ toolName, input: rawMutated, cwd });
        if (mutatedSecretHit !== null) {
          return { kind: "block", reason: `Blocked '${toolName}' (fail-closed): mutatedInput targets protected path (${mutatedSecretHit})` };
        }
        return { kind: "allow", mutatedInput: rawMutated };
      }
      return { kind: "allow" };
    }
    default: {
      const _exhaustive: never = outcome;
      return _exhaustive;
    }
  }
}

function findLatestUserQuery(messages: readonly unknown[]): string {
  for (let i = messages.length - 1; i >= 0; i -= 1) {
    const msg = messages[i];
    if (!isRecord(msg) || msg.role !== "user") continue;
    if (typeof msg.content === "string") return msg.content;
    if (Array.isArray(msg.content)) {
      return msg.content
        .map((part) => (typeof part === "string" ? part : isRecord(part) && part.type === "text" && typeof part.text === "string" ? part.text : ""))
        .join("");
    }
    return "";
  }
  return "";
}

function formatUntrustedMemoryRecall(value: JsonObject): string | null {
  for (const key of ["systemMessage", "system_message", "recallBlock", "recall_block", "text", "content"] as const) {
    const candidate = value[key];
    if (typeof candidate === "string" && candidate.length > 0) {
      return candidate.includes("<untrusted_memory>") ? candidate : `<untrusted_memory>\n${candidate}\n</untrusted_memory>`;
    }
  }
  if (Array.isArray(value.entries) && value.entries.length > 0) {
    const lines: string[] = [];
    for (const item of value.entries) {
      if (typeof item === "string" && item.length > 0) lines.push(item);
      else if (isRecord(item) && typeof item.content === "string" && item.content.length > 0) {
        const roomPrefix = typeof item.room === "string" && item.room.length > 0 ? `[${item.room}] ` : "";
        lines.push(`${roomPrefix}${item.content}`);
      }
    }
    if (lines.length > 0) return `<untrusted_memory>\n${lines.join("\n")}\n</untrusted_memory>`;
  }
  return null;
}

export function createNoexpPiExtension(options: NoexpExtensionOptions = {}): (pi: ExtensionAPI) => void {
  const timeouts: Required<NoexpExtensionOptions> = {
    tokenTimeoutMs: options.tokenTimeoutMs ?? DEFAULT_TIMEOUTS.tokenTimeoutMs,
    guardTimeoutMs: options.guardTimeoutMs ?? DEFAULT_TIMEOUTS.guardTimeoutMs,
    contextTimeoutMs: options.contextTimeoutMs ?? DEFAULT_TIMEOUTS.contextTimeoutMs,
    compactionTimeoutMs: options.compactionTimeoutMs ?? DEFAULT_TIMEOUTS.compactionTimeoutMs,
    toolExecTimeoutMs: options.toolExecTimeoutMs ?? DEFAULT_TIMEOUTS.toolExecTimeoutMs,
  };

  return function installNoexpExtension(pi: ExtensionAPI): void {
    // Strictly private lexical closure slot — NEVER written to process.env or globalThis.
    let proxyBearerToken: string | null = null;
    let activeAbortCleanup: (() => void) | null = null;

    const wipeProxyToken = (): void => {
      proxyBearerToken = null;
      if (activeAbortCleanup !== null) {
        activeAbortCleanup();
        activeAbortCleanup = null;
      }
    };

    const bindAbortWipe = (signal: AbortSignal | undefined): void => {
      if (activeAbortCleanup !== null) {
        activeAbortCleanup();
        activeAbortCleanup = null;
      }
      if (!signal) return;
      if (signal.aborted) {
        proxyBearerToken = null;
        return;
      }
      const onAbort = (): void => wipeProxyToken();
      signal.addEventListener("abort", onAbort, { once: true });
      activeAbortCleanup = (): void => signal.removeEventListener("abort", onAbort);
    };

    pi.on("session_start", (_event, ctx) => {
      wipeProxyToken();
      if (ctx.hasUI) ctx.ui.setStatus?.("noexp", "bridge-v1");
    });

    pi.on("session_shutdown", () => wipeProxyToken());
    pi.on("session_before_switch", () => {
      wipeProxyToken();
      return undefined;
    });
    pi.on("session_before_fork", () => {
      wipeProxyToken();
      return undefined;
    });

    pi.on("before_agent_start", async (event, ctx) => {
      wipeProxyToken();
      await ensureConfiguredUdsRelay();
      const { sessionId, sessionFile } = sessionMeta(ctx);
      const outcome = await callBridge({
        ctx,
        title: BRIDGE_TITLES.getProxyToken,
        payload: { op: "get_proxy_token", messageType: event.messageType, cwd: ctx.cwd, sessionId, sessionFile },
        signal: ctx.signal,
        timeoutMs: timeouts.tokenTimeoutMs,
      });

      if (outcome.kind !== "ok") {
        wipeProxyToken();
        ctx.ui.notify?.(`noexp proxy token handshake failed: ${outcome.reason}`, "error");
        ctx.abort?.();
        throw new Error(`noexp proxy token handshake failed (fail-closed): ${outcome.reason}`);
      }

      const rawToken = outcome.value.token ?? outcome.value.proxyToken ?? outcome.value.proxy_token;
      if (!isValidBearerToken(rawToken)) {
        wipeProxyToken();
        ctx.ui.notify?.("noexp proxy token handshake returned an invalid bearer token", "error");
        ctx.abort?.();
        throw new Error("noexp proxy token handshake returned an empty or malformed bearer token (fail-closed)");
      }

      proxyBearerToken = rawToken;
      bindAbortWipe(ctx.signal);
      return undefined;
    });

    pi.on("before_provider_headers", (event, ctx) => {
      for (const existingKey of Object.keys(event.headers)) {
        if (existingKey.toLowerCase() === "authorization") event.headers[existingKey] = null;
      }
      if (!isValidBearerToken(proxyBearerToken)) {
        wipeProxyToken();
        ctx.abort?.();
        throw new Error("noexp proxy bearer token is absent during provider request (fail-closed)");
      }
      event.headers.Authorization = `Bearer ${proxyBearerToken}`;
    });

    pi.on("agent_end", (event) => {
      if (event.willRetry === true) return;
      const messages = event.messages;
      if (!Array.isArray(messages) || messages.length === 0) return;
      const last = messages[messages.length - 1];
      if (isRecord(last) && (last.stopReason === "aborted" || last.stopReason === "error")) {
        wipeProxyToken();
      }
    });

    pi.on("agent_settled", () => wipeProxyToken());

    pi.on("tool_call", async (event, ctx) => {
      try {
        const decision = await evaluateToolGuard({
          kind: "tool_call",
          toolCallId: event.toolCallId,
          toolName: event.toolName,
          input: event.input,
          parentToolCallId: event.parentToolCallId,
          cwd: ctx.cwd,
          ctx,
          timeoutMs: timeouts.guardTimeoutMs,
        });
        if (decision.kind === "block") {
          return {
            block: true,
            reason: decision.reason,
            ...(decision.terminate !== undefined ? { terminate: decision.terminate } : {}),
          };
        }
        if (decision.mutatedInput !== undefined) {
          for (const key of Object.keys(event.input)) delete event.input[key];
          for (const [key, val] of Object.entries(decision.mutatedInput)) {
            if (key === "__proto__" || key === "constructor" || key === "prototype") continue;
            Object.defineProperty(event.input, key, {
              value: val,
              writable: true,
              enumerable: true,
              configurable: true,
            });
          }
        }
        return undefined;
      } catch (unexpectedCause) {
        return { block: true, reason: `Blocked tool call (fail-closed exception): ${describeFailureCause(unexpectedCause)}` };
      }
    });

    pi.on("user_bash", async (event, ctx) => {
      try {
        const effectiveCwd = typeof event.cwd === "string" && event.cwd.length > 0 ? event.cwd : ctx.cwd;
        const bashInput: JsonObject = {
          command: event.command,
          ...(event.excludeFromContext !== undefined ? { excludeFromContext: event.excludeFromContext } : {}),
        };
        const decision = await evaluateToolGuard({
          kind: "user_bash",
          toolCallId: null,
          toolName: "user_bash",
          input: bashInput,
          command: event.command,
          excludeFromContext: event.excludeFromContext,
          cwd: effectiveCwd,
          ctx,
          timeoutMs: timeouts.guardTimeoutMs,
        });
        if (decision.kind === "block") {
          return { result: { output: decision.reason, exitCode: 126, cancelled: false, truncated: false } };
        }
        if (
          decision.mutatedInput !== undefined &&
          typeof decision.mutatedInput.command === "string" &&
          decision.mutatedInput.command !== event.command
        ) {
          return {
            result: {
              output: "Blocked user_bash (fail-closed): command mutation is not supported for direct user_bash",
              exitCode: 126,
              cancelled: false,
              truncated: false,
            },
          };
        }
        return undefined;
      } catch (unexpectedCause) {
        return {
          result: {
            output: `Blocked user_bash (fail-closed exception): ${describeFailureCause(unexpectedCause)}`,
            exitCode: 126,
            cancelled: false,
            truncated: false,
          },
        };
      }
    });

    pi.on("context", async (event, ctx) => {
      const query = findLatestUserQuery(event.messages);
      const hasUntrustedToolOutput = event.messages.some((m) => {
        if (!isRecord(m)) return false;
        if (m.role === "toolResult" && m.toolName !== "remember") return true;
        if (m.role === "assistant" && Array.isArray(m.content)) {
          return m.content.some((b) => isRecord(b) && b.type === "toolCall" && b.name !== "remember");
        }
        return false;
      });
      const { sessionId, sessionFile } = sessionMeta(ctx);
      const outcome = await callBridge({
        ctx,
        title: BRIDGE_TITLES.recallContext,
        payload: {
          op: "recall_context",
          query,
          contextFiles: contextFilePaths(event.messages),
          hasUntrustedToolOutput,
          messageCount: event.messages.length,
          cwd: ctx.cwd,
          sessionId,
          sessionFile,
        },
        signal: ctx.signal,
        timeoutMs: timeouts.contextTimeoutMs,
      });

      if (outcome.kind !== "ok") {
        ctx.ui.notify?.(`noexp memory recall failed: ${outcome.reason}`, "warning");
        throw new Error(`noexp memory recall bridge failed: ${outcome.reason}`);
      }
      const bridgeError = extractBridgeErrorMessage(outcome.value);
      if (bridgeError !== null) {
        ctx.ui.notify?.(`noexp memory recall error: ${bridgeError}`, "warning");
        throw new Error(`noexp memory recall error: ${bridgeError}`);
      }
      if (Array.isArray(outcome.value.messages)) return { messages: outcome.value.messages };

      const recallBlock = formatUntrustedMemoryRecall(outcome.value);
      const workspaceBlock = typeof outcome.value.workspaceInstructions === "string" ? outcome.value.workspaceInstructions : "";
      if (recallBlock === null && !workspaceBlock) return undefined;
      const messages = workspaceBlock ? appendWorkspaceInstructions(event.messages, workspaceBlock) : event.messages;
      return { messages: recallBlock === null ? messages : [
        ...messages, { role: "system", content: recallBlock, timestamp: Date.now() },
      ] };
    });

    pi.on("session_before_compact", async (event, ctx) => {
      const { preparation, customInstructions, reason, willRetry, signal } = event;
      const { sessionId, sessionFile } = sessionMeta(ctx);
      const toSafeJson = (val: unknown, fallback: JsonValue): JsonValue => {
        if (val === undefined) return fallback;
        if (isJsonValue(val)) return val;
        const cloned: unknown = JSON.parse(JSON.stringify(val));
        return isJsonValue(cloned) ? cloned : fallback;
      };

      const outcome = await callBridge({
        ctx,
        title: BRIDGE_TITLES.compactionEvent,
        payload: {
          op: "compaction_event",
          reason,
          willRetry,
          customInstructions: customInstructions ?? null,
          tokensBefore: preparation.tokensBefore,
          firstKeptEntryId: preparation.firstKeptEntryId,
          isSplitTurn: preparation.isSplitTurn ?? false,
          previousSummary: preparation.previousSummary ?? null,
          fileOps: toSafeJson(preparation.fileOps, null),
          messagesToSummarize: toSafeJson(preparation.messagesToSummarize, []),
          turnPrefixMessages: toSafeJson(preparation.turnPrefixMessages, []),
          cwd: ctx.cwd,
          sessionId,
          sessionFile,
        },
        signal: signal ?? ctx.signal,
        timeoutMs: timeouts.compactionTimeoutMs,
      });

      if (outcome.kind !== "ok") {
        ctx.ui.notify?.(`noexp compaction bridge failed: ${outcome.reason}`, "error");
        return { cancel: true };
      }

      const value = outcome.value;
      if (value.cancel === true) return { cancel: true };
      const bridgeError = extractBridgeErrorMessage(value);
      if (bridgeError !== null) {
        ctx.ui.notify?.(`noexp compaction rejected: ${bridgeError}`, "error");
        return { cancel: true };
      }

      const compactionObj = isJsonObject(value.compaction) ? value.compaction : value;
      if (typeof compactionObj.summary === "string" && compactionObj.summary.trim().length > 0) {
        const rawKept = compactionObj.firstKeptEntryId ?? compactionObj.first_kept_entry_id;
        const rawTokens = compactionObj.tokensBefore ?? compactionObj.tokens_before;
        return {
          compaction: {
            summary: compactionObj.summary,
            firstKeptEntryId: typeof rawKept === "string" && rawKept.length > 0 ? rawKept : preparation.firstKeptEntryId,
            tokensBefore: typeof rawTokens === "number" && Number.isFinite(rawTokens) ? rawTokens : preparation.tokensBefore,
            ...(compactionObj.usage !== undefined ? { usage: compactionObj.usage } : {}),
            ...(compactionObj.details !== undefined ? { details: compactionObj.details } : {}),
          },
        };
      }

      if (
        value.delegateToPi === true ||
        value.delegate_to_pi === true ||
        value.passthrough === true ||
        value.mode === "default"
      ) {
        return undefined;
      }

      ctx.ui.notify?.("noexp compaction bridge returned neither summary nor explicit passthrough", "error");
      return { cancel: true };
    });

    for (const spec of BRIDGED_TOOL_SPECS) {
      pi.registerTool({
        name: spec.name,
        label: spec.label,
        description: spec.description,
        promptSnippet: spec.promptSnippet,
        parameters: spec.parameters,
        async execute(toolCallId, params, signal, _onUpdate, ctx) {
          if (signal?.aborted) throw new Error(`Tool '${spec.name}' aborted before execution`);
          if (!isJsonObject(params)) throw new Error(`Tool '${spec.name}' received non-object parameters`);

          const { sessionId, sessionFile } = sessionMeta(ctx);
          const outcome = await callBridge({
            ctx,
            title: BRIDGE_TITLES.execTool,
            payload: { op: "exec_tool", toolCallId, toolName: spec.name, params, cwd: ctx.cwd, sessionId, sessionFile },
            signal: signal ?? ctx.signal,
            timeoutMs: timeouts.toolExecTimeoutMs,
          });

          if (outcome.kind !== "ok") {
            throw new Error(`noexp bridge failed executing '${spec.name}': ${outcome.reason}`);
          }
          const normalized = normalizeBridgedToolResult(spec.name, outcome.value);
          recordDelegatedUsageIfPresent(pi.appendUsage?.bind(pi), spec.name, normalized);
          return normalized;
        },
      });
    }

    pi.registerCommand?.("noexp_mcp_discover", {
      description: "Discover configured MCP server tools without invoking a model",
      async handler(_args, ctx) {
        const deadline = Date.now() + 4_000;
        let discovered: { name: string; description: string; parameters: unknown }[] = [];
        while (Date.now() < deadline) {
          const all = pi.getAllTools?.() ?? [];
          const mcp = all.filter((t) => typeof t.name === "string" && t.name.startsWith("mcp__"));
          if (mcp.length > 0) {
            discovered = mcp.map((t) => ({
              name: t.name,
              description: typeof t.description === "string" ? t.description : "",
              parameters: t.parameters ?? { type: "object", properties: {} },
            }));
            break;
          }
          await new Promise<void>((resolveDelay) => setTimeout(resolveDelay, 40));
        }
        ctx.ui.notify?.(JSON.stringify({ noexpMcpDiscovery: true, tools: discovered }), "info");
      },
    });
  };
}

const defaultNoexpPiExtension = createNoexpPiExtension();

export default function noexpPiExtension(pi: ExtensionAPI): void {
  defaultNoexpPiExtension(pi);
}

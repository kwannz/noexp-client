/**
 * 职责：Web/LAN 壳层 HTTP 会话鉴权、`/api/command` 调用、SSE 事件流订阅、断线重放与构建版本一致性校验。
 * 边界与依赖：依赖 `@/core/bindings`、`@/core/errors`、`@/core/log` 与 `./{types,keepalive}`，不依赖业务层。
 * 核心不变量/约束：CSRF 401 自动单次刷新重试；事件流按 `runId` 严格单调序号去重并在缺口时触发 `/api/events/replay`；页面与服务端构建哈希不一致时立即熔断。
 */
import type { AppErrorPayload, Command, ErrorClass, RunEvent } from "@/core/bindings";
import { CommandError } from "@/core/errors";
import { logError, logWarn } from "@/core/log";
import type { CommandName, CommandOf, CommandOptions, CommandResult } from "@/core/transport/types";
import { commandBody } from "@/core/transport/keepalive";

export type HarnessEventName = RunEvent["event"];
export type HarnessEventPayload<K extends HarnessEventName> = Extract<RunEvent, { event: K }>["payload"];

export type TransportResyncReason =
  | { kind: "lagged"; skipped: number }
  | { kind: "reconnected"; attempt: number };

declare const __NOEXP_BUILD__: string | null | undefined;
const PAGE_BUILD: string | null = typeof __NOEXP_BUILD__ === "string" ? __NOEXP_BUILD__ : null;

export interface StaleBuild {
  pageBuild: string;
  serverBuild: string;
}

export interface HttpShellClientOptions {
  baseUrl?: string;
  fetchImpl?: typeof fetch;
  onTransportResync?: (reason: TransportResyncReason) => void;
  useGlobalBus?: boolean;
  pageBuild?: string | null;
}

export interface EventReplayBatchResponse {
  events: Array<RunEvent & { streamId: number }>;
  resyncRequired: boolean;
  headStreamId: number;
}

export interface HttpShellClient {
  ensureSession(forceRefresh?: boolean): Promise<string>;
  lanMode(): Promise<boolean>;
  sendCommand<C extends CommandName>(command: CommandOf<C>, options?: CommandOptions): Promise<CommandResult<C>>;
  replayEvents(params: { runId?: string; sinceSeq?: number; sinceId?: number }): Promise<EventReplayBatchResponse>;
  listen<K extends HarnessEventName>(
    eventName: K,
    handler: (payload: HarnessEventPayload<K>) => void,
  ): Promise<() => void>;
  onTransportResync(handler: (reason: TransportResyncReason) => void): () => void;
}

const globalResyncListeners = new Set<(reason: TransportResyncReason) => void>();
export function subscribeTransportResync(handler: (reason: TransportResyncReason) => void): () => void {
  globalResyncListeners.add(handler);
  return () => {
    globalResyncListeners.delete(handler);
  };
}

let staleBuild: StaleBuild | null = null;
const staleBuildListeners = new Set<() => void>();
export function getStaleBuild(): StaleBuild | null {
  return staleBuild;
}
export function subscribeStaleBuild(handler: () => void): () => void {
  staleBuildListeners.add(handler);
  return () => {
    staleBuildListeners.delete(handler);
  };
}

function isRecord(val: unknown): val is Record<string, unknown> {
  return typeof val === "object" && val !== null;
}

function isErrorClass(val: unknown): val is ErrorClass {
  return val === "user_fixable" || val === "transient" || val === "bug";
}

function optStr(val: unknown): string | null {
  return typeof val === "string" && val.trim().length > 0 ? val.trim() : null;
}

function optLine(val: unknown): number | null {
  return typeof val === "number" && Number.isFinite(val) && val > 0 ? Math.trunc(val) : null;
}

function statusError(status: number, message: string): CommandError {
  return new CommandError(
    {
      code: status === 401 ? "SRV-401" : `SRV-${status}`,
      class: status >= 400 && status < 500 ? "user_fixable" : "transient",
      message,
      detail: message,
      causes: [],
      runId: null,
      sourceFile: null,
      sourceLine: null,
      modulePath: null,
    },
    status,
  );
}

function parseAppErrorRecord(candidate: Record<string, unknown>, fallback: string, status: number): AppErrorPayload {
  const message = optStr(candidate.message) ?? optStr(candidate.detail) ?? `${fallback} (HTTP ${status})`;
  return {
    code: optStr(candidate.code) ?? (status === 401 ? "SRV-401" : `SRV-${status}`),
    class: isErrorClass(candidate.class) ? candidate.class : status >= 400 && status < 500 ? "user_fixable" : "transient",
    message,
    detail: optStr(candidate.detail) ?? message,
    causes: Array.isArray(candidate.causes) ? candidate.causes.filter((c): c is string => typeof c === "string") : [],
    runId: optStr(candidate.runId ?? candidate.run_id),
    sourceFile: optStr(candidate.sourceFile ?? candidate.source_file),
    sourceLine: optLine(candidate.sourceLine ?? candidate.source_line),
    modulePath: optStr(candidate.modulePath ?? candidate.module_path),
  };
}

async function readStructuredHttpError(resp: Response, fallback: string): Promise<CommandError> {
  const status = resp.status;
  const raw = (await resp.text()).trim();
  if (!raw) return statusError(status, `${fallback} (HTTP ${status})`);
  try {
    const parsed: unknown = JSON.parse(raw);
    if (isRecord(parsed)) {
      if (typeof parsed.code === "string" || typeof parsed.message === "string") {
        return new CommandError(parseAppErrorRecord(parsed, fallback, status), status);
      }
      if (isRecord(parsed.error)) {
        return new CommandError(parseAppErrorRecord(parsed.error, fallback, status), status);
      }
      if (typeof parsed.error === "string" && parsed.error.trim()) {
        return statusError(status, parsed.error.trim());
      }
    }
  } catch {
    return statusError(status, raw);
  }
  return statusError(status, raw);
}

interface ParsedSseFrame {
  id: string | null;
  data: string;
}

function parseSseFrames(buffer: string, onFrame: (frame: ParsedSseFrame) => void): string {
  const blocks = buffer.replace(/\r\n/g, "\n").split("\n\n");
  const remainder = blocks.pop() ?? "";
  for (const block of blocks) {
    let frameId: string | null = null;
    const dataLines: string[] = [];
    for (const line of block.split("\n")) {
      if (line.startsWith("id:")) {
        const rawId = line.slice(3).trim();
        if (rawId) frameId = rawId;
      } else if (line.startsWith("data:")) {
        dataLines.push(line.slice(5).trimStart());
      }
    }
    if (dataLines.length > 0) onFrame({ id: frameId, data: dataLines.join("\n") });
  }
  return remainder;
}

const RUN_EVENT_NAMES: ReadonlySet<string> = new Set<HarnessEventName>([
  "run:phase", "run:attempt_reset", "run:reasoning", "run:delta", "run:usage", "run:done", "run:error",
  "compaction:start", "compaction:end", "group:round", "queue:updated", "ask:required", "ask:resolved",
  "browser:space_updated", "ssh:status_updated", "conversation:title_updated", "conversation:workspace_created",
]);

function isReplayedRunEvent(item: unknown): item is RunEvent & { streamId: number } {
  return isRecord(item) && typeof item.streamId === "number" && typeof item.event === "string" && RUN_EVENT_NAMES.has(item.event) && "payload" in item;
}

function parseReplayBatch(raw: unknown): EventReplayBatchResponse {
  if (!isRecord(raw) || !Array.isArray(raw.events)) {
    return { events: [], resyncRequired: true, headStreamId: 0 };
  }
  return {
    events: raw.events.filter(isReplayedRunEvent),
    resyncRequired: raw.resyncRequired === true,
    headStreamId: typeof raw.headStreamId === "number" ? raw.headStreamId : 0,
  };
}

export function createHttpShellClient(options: HttpShellClientOptions = {}): HttpShellClient {
  const baseUrl = (options.baseUrl ?? "").replace(/\/+$/, "");
  const fetchImpl = options.fetchImpl ?? globalThis.fetch.bind(globalThis);
  const useGlobalBus = options.useGlobalBus ?? options.fetchImpl === undefined;
  const pageBuild = options.pageBuild === undefined ? PAGE_BUILD : options.pageBuild;

  let csrfToken: string | null = null;
  let lanMode: boolean | null = null;
  let pendingSession: Promise<string> | null = null;

  const resyncListeners = new Set<(reason: TransportResyncReason) => void>();
  if (options.onTransportResync) resyncListeners.add(options.onTransportResync);

  const listeners = new Map<string, Set<(payload: never) => void>>();
  let streamAbort: AbortController | null = null;
  let retryTimer: ReturnType<typeof setTimeout> | null = null;
  let retryResolve: (() => void) | null = null;
  let streamRunning = false;
  let pageSuspended = false;
  let observingPage = false;
  let hasConnectedOnce = false;
  let reconnectAttempt = 0;
  let lastEventId: number | null = null;
  let stoppedAsStale = false;
  let warnedUnknownServerBuild = false;
  const lastSeqByRun = new Map<string, number>();
  const replayInFlightByRun = new Set<string>();

  const emitResync = (reason: TransportResyncReason) => {
    for (const cb of resyncListeners) cb(reason);
    if (useGlobalBus) {
      for (const cb of globalResyncListeners) cb(reason);
    }
  };

  const pageIsStale = (resp: Response): boolean => {
    if (pageBuild === null) return false;
    const serverBuild = resp.headers.get("x-noexp-build");
    if (serverBuild === null) {
      if (!warnedUnknownServerBuild) {
        warnedUnknownServerBuild = true;
        logWarn("transport", "server_build_unknown", "The server reports no build identity; a stale page cannot be detected");
      }
      return false;
    }
    if (serverBuild === pageBuild) return false;
    stoppedAsStale = true;
    logError("transport", "stale_page_build", `Page build ${pageBuild} differs from server build ${serverBuild}`);
    if (useGlobalBus && staleBuild === null) {
      staleBuild = { pageBuild, serverBuild };
      for (const cb of staleBuildListeners) cb();
    }
    return true;
  };

  const totalListeners = (): number => {
    let count = 0;
    for (const set of listeners.values()) count += set.size;
    return count;
  };

  const wakeRetryLoop = () => {
    if (retryTimer !== null) {
      clearTimeout(retryTimer);
      retryTimer = null;
    }
    if (retryResolve) {
      const done = retryResolve;
      retryResolve = null;
      done();
    }
  };

  const ensureSession = async (forceRefresh = false): Promise<string> => {
    if (csrfToken && !forceRefresh) return csrfToken;
    if (pendingSession) return pendingSession;
    pendingSession = (async () => {
      const resp = await fetchImpl(`${baseUrl}/api/auth/session`, { method: "GET", credentials: "same-origin" });
      if (!resp.ok) {
        csrfToken = null;
        throw await readStructuredHttpError(resp, "Session request failed");
      }
      const data: unknown = await resp.json();
      const csrf = isRecord(data) && typeof data.csrfToken === "string" && data.csrfToken.trim() ? data.csrfToken : null;
      const lan = isRecord(data) && typeof data.lanMode === "boolean" ? data.lanMode : null;
      if (csrf === null || lan === null) {
        const missing = csrf === null ? "csrfToken" : "lanMode";
        csrfToken = null;
        throw new CommandError(
          {
            code: "SRV-500",
            class: "bug",
            message: `Server auth response omitted ${missing}`,
            detail: `Server auth response omitted ${missing}`,
            causes: [],
            runId: null,
            sourceFile: null,
            sourceLine: null,
            modulePath: null,
          },
          500,
        );
      }
      csrfToken = csrf;
      lanMode = lan;
      return csrfToken;
    })();
    try {
      return await pendingSession;
    } finally {
      pendingSession = null;
    }
  };

  const postCommandOnce = (command: Command, csrf: string, options?: CommandOptions): Promise<Response> =>
    fetchImpl(`${baseUrl}/api/command`, {
      method: "POST",
      credentials: "same-origin",
      keepalive: options?.keepalive === true,
      headers: { "Content-Type": "application/json", "X-Noexp-Csrf": csrf },
      body: commandBody(command),
    });

  const sendCommand = async <C extends CommandName>(
    command: CommandOf<C>,
    options?: CommandOptions,
  ): Promise<CommandResult<C>> => {
    let csrf = await ensureSession(false);
    let resp = await postCommandOnce(command, csrf, options);
    if (resp.status === 401) {
      csrfToken = null;
      csrf = await ensureSession(true);
      resp = await postCommandOnce(command, csrf, options);
    }
    if (!resp.ok) {
      if (resp.status === 401) csrfToken = null;
      throw await readStructuredHttpError(resp, `Command ${command.cmd} failed`);
    }
    if (resp.status === 204) return JSON.parse("null");
    const text = await resp.text();
    return text.trim() ? JSON.parse(text) : JSON.parse("null");
  };

  const replayEvents = async (params: {
    runId?: string;
    sinceSeq?: number;
    sinceId?: number;
  }): Promise<EventReplayBatchResponse> => {
    const query = new URLSearchParams();
    if (params.runId) query.set("run_id", params.runId);
    if (typeof params.sinceSeq === "number" && Number.isFinite(params.sinceSeq)) {
      query.set("since_seq", String(Math.max(0, Math.trunc(params.sinceSeq))));
    }
    if (typeof params.sinceId === "number" && Number.isFinite(params.sinceId)) {
      query.set("since_id", String(Math.max(0, Math.trunc(params.sinceId))));
    }
    const qs = query.toString();
    const url = `${baseUrl}/api/events/replay${qs ? `?${qs}` : ""}`;
    let csrf = await ensureSession(false);
    let resp = await fetchImpl(url, { method: "GET", credentials: "same-origin", headers: { "X-Noexp-Csrf": csrf } });
    if (resp.status === 401) {
      csrfToken = null;
      csrf = await ensureSession(true);
      resp = await fetchImpl(url, { method: "GET", credentials: "same-origin", headers: { "X-Noexp-Csrf": csrf } });
    }
    if (!resp.ok) throw await readStructuredHttpError(resp, "Event replay failed");
    return parseReplayBatch(await resp.json());
  };

  const deliverParsedEvent = (eventName: string, payload: unknown, fromReplay: boolean) => {
    const payloadObj = isRecord(payload) ? payload : null;
    const runId = typeof payloadObj?.runId === "string" && payloadObj.runId.length > 0 ? payloadObj.runId : null;
    const seq =
      typeof payloadObj?.seq === "number" && Number.isFinite(payloadObj.seq) && payloadObj.seq > 0
        ? Math.trunc(payloadObj.seq)
        : null;

    if (runId !== null && seq !== null) {
      const lastSeq = lastSeqByRun.get(runId) ?? 0;
      if (seq <= lastSeq) return;
      if (!fromReplay && lastSeq > 0 && seq > lastSeq + 1) {
        if (!replayInFlightByRun.has(runId)) {
          replayInFlightByRun.add(runId);
          void replayEvents({ runId, sinceSeq: lastSeq })
            .then((batch) => {
              if (batch.resyncRequired) {
                emitResync({ kind: "lagged", skipped: seq - lastSeq - 1 });
                return;
              }
              for (const item of batch.events) {
                if (Number.isFinite(item.streamId) && (lastEventId === null || item.streamId > lastEventId)) {
                  lastEventId = Math.trunc(item.streamId);
                }
                deliverParsedEvent(item.event, item.payload, true);
              }
            })
            .catch((err) => {
              logError("transport", "event_replay_request_failed", err, runId);
              emitResync({ kind: "lagged", skipped: seq - lastSeq - 1 });
            })
            .finally(() => {
              replayInFlightByRun.delete(runId);
            });
        }
        return;
      }
      lastSeqByRun.set(runId, seq);
    }

    const bucket = listeners.get(eventName);
    if (!bucket) return;
    for (const cb of bucket) Reflect.apply(cb, undefined, [payload]);
  };

  const dispatchEvent = (frame: ParsedSseFrame) => {
    if (frame.id !== null) {
      const parsedId = Number.parseInt(frame.id, 10);
      if (Number.isFinite(parsedId) && parsedId > 0) {
        if (lastEventId !== null && parsedId <= lastEventId) return;
        lastEventId = parsedId;
      }
    }
    let parsed: unknown;
    try {
      parsed = JSON.parse(frame.data);
    } catch (err) {
      logError("transport", "invalid_event_frame_json", err);
      return;
    }
    if (!isRecord(parsed) || typeof parsed.event !== "string") return;

    if (parsed.event === "system:lagged") {
      const p = isRecord(parsed.payload) ? parsed.payload : null;
      const skipped =
        typeof p?.skipped === "number" && Number.isFinite(p.skipped) ? Math.max(1, Math.trunc(p.skipped)) : 1;
      emitResync({ kind: "lagged", skipped });
      return;
    }

    if (parsed.event === "system:resync") {
      const p = isRecord(parsed.payload) ? parsed.payload : null;
      if (typeof p?.headStreamId === "number" && Number.isFinite(p.headStreamId) && p.headStreamId >= 0) {
        const head = Math.trunc(p.headStreamId);
        lastEventId = head > 0 ? head : null;
      } else {
        lastEventId = null;
      }
      lastSeqByRun.clear();
      emitResync({ kind: "lagged", skipped: 1 });
      return;
    }

    deliverParsedEvent(parsed.event, parsed.payload, false);
  };

  const suspendPage = () => {
    pageSuspended = true;
    streamAbort?.abort();
    wakeRetryLoop();
  };
  const resumePage = () => {
    pageSuspended = false;
    startEventLoop();
  };
  const observePage = (enabled: boolean) => {
    if (!useGlobalBus || typeof window === "undefined" || observingPage === enabled) return;
    observingPage = enabled;
    if (enabled) {
      window.addEventListener("pagehide", suspendPage);
      window.addEventListener("pageshow", resumePage);
    } else {
      window.removeEventListener("pagehide", suspendPage);
      window.removeEventListener("pageshow", resumePage);
    }
  };
  const startEventLoop = () => {
    if (streamRunning || stoppedAsStale || pageSuspended || totalListeners() === 0) return;
    streamRunning = true;

    const run = async () => {
      let retryDelayMs = 100;
      while (totalListeners() > 0 && !pageSuspended) {
        const controller = new AbortController();
        streamAbort = controller;
        try {
          const csrf = await ensureSession(false);
          const streamHeaders: Record<string, string> = { Accept: "text/event-stream", "X-Noexp-Csrf": csrf };
          if (lastEventId !== null) streamHeaders["Last-Event-ID"] = String(lastEventId);
          const resp = await fetchImpl(`${baseUrl}/api/events`, {
            method: "GET",
            credentials: "same-origin",
            headers: streamHeaders,
            signal: controller.signal,
          });
          if (resp.status === 401) {
            csrfToken = null;
            throw await readStructuredHttpError(resp, "Event stream session expired");
          }
          if (!resp.ok || !resp.body) {
            throw await readStructuredHttpError(resp, `Event stream failed with HTTP ${resp.status}`);
          }
          if (pageIsStale(resp)) {
            controller.abort();
            break;
          }
          if (hasConnectedOnce) {
            reconnectAttempt += 1;
            emitResync({ kind: "reconnected", attempt: reconnectAttempt });
          } else {
            hasConnectedOnce = true;
          }
          retryDelayMs = 100;
          const reader = resp.body.getReader();
          const decoder = new TextDecoder("utf-8");
          let buffer = "";
          while (totalListeners() > 0) {
            const { done, value } = await reader.read();
            if (done) break;
            if (value) {
              buffer += decoder.decode(value, { stream: true });
              buffer = parseSseFrames(buffer, dispatchEvent);
            }
          }
          buffer += decoder.decode();
          if (buffer.trim()) parseSseFrames(`${buffer}\n\n`, dispatchEvent);
        } catch (err) {
          if (controller.signal.aborted || totalListeners() === 0) break;
          logError("transport", "event_stream_interrupted", err);
        } finally {
          controller.abort();
          if (streamAbort === controller) streamAbort = null;
        }

        if (totalListeners() === 0 || pageSuspended) break;
        await new Promise<void>((resolve) => {
          retryResolve = resolve;
          retryTimer = setTimeout(() => {
            retryTimer = null;
            retryResolve = null;
            resolve();
          }, retryDelayMs);
        });
        retryDelayMs = Math.min(retryDelayMs * 2, 5000);
      }
      streamRunning = false;
      if (totalListeners() > 0 && !pageSuspended && !stoppedAsStale) startEventLoop();
    };
    void run();
  };

  const listen = async <K extends HarnessEventName>(
    eventName: K,
    handler: (payload: HarnessEventPayload<K>) => void,
  ): Promise<() => void> => {
    let bucket = listeners.get(eventName);
    if (!bucket) {
      bucket = new Set();
      listeners.set(eventName, bucket);
    }
    bucket.add(handler);
    observePage(true);
    startEventLoop();

    return () => {
      const current = listeners.get(eventName);
      if (current) {
        current.delete(handler);
        if (current.size === 0) listeners.delete(eventName);
      }
      if (totalListeners() === 0) {
        observePage(false);
        if (streamAbort) {
          streamAbort.abort();
          streamAbort = null;
        }
        wakeRetryLoop();
      }
    };
  };

  return {
    ensureSession,
    async lanMode() {
      await ensureSession(false);
      if (lanMode === null) throw new Error("Server session did not report lanMode");
      return lanMode;
    },
    sendCommand,
    replayEvents,
    listen,
    onTransportResync(handler) {
      resyncListeners.add(handler);
      return () => {
        resyncListeners.delete(handler);
      };
    },
  };
}

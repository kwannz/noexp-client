import type {
  AppErrorPayload,
  Command,
  ErrorClass,
  RunEvent,
} from "@/core/bindings";
import { CommandError } from "@/core/errors";
import { logError, logWarn } from "@/core/log";
import type { CommandOptions } from "@/core/transport/types";
import { commandBody } from "@/core/transport/keepalive";

export type HarnessEventName = RunEvent["event"];
export type HarnessEventPayload<K extends HarnessEventName> = Extract<
  RunEvent,
  { event: K }
>["payload"];

export type TransportResyncReason =
  | { kind: "lagged"; skipped: number }
  | { kind: "reconnected"; attempt: number };

/** Set by `vite build` (see `vite.config.ts`); absent under the dev server and in Node bundles. */
declare const __NOEXP_BUILD__: string | null | undefined;
const PAGE_BUILD: string | null =
  typeof __NOEXP_BUILD__ === "string" ? __NOEXP_BUILD__ : null;

/** The server now serves a different bundle than the one running in this page. */
export interface StaleBuild {
  pageBuild: string;
  serverBuild: string;
}

export interface HttpShellClientOptions {
  baseUrl?: string;
  fetchImpl?: typeof fetch;
  onTransportResync?: (reason: TransportResyncReason) => void;
  /** When false, skip publishing to module-level global listeners (useful for isolated unit tests). */
  useGlobalBus?: boolean;
  /** The build of the bundle running in this page; defaults to the one `vite build` compiled in. */
  pageBuild?: string | null;
}

export interface EventReplayBatchResponse {
  events: Array<{
    streamId: number;
    event: HarnessEventName;
    payload: unknown;
  }>;
  resyncRequired: boolean;
  headStreamId: number;
}

export interface HttpShellClient {
  ensureSession(forceRefresh?: boolean): Promise<string>;
  /** Whether the server reports LAN mode (started with `--lan` / a non-loopback `--bind`). */
  lanMode(): Promise<boolean>;
  sendCommand<T>(command: Command, options?: CommandOptions): Promise<T>;
  replayEvents(params: {
    runId?: string;
    sinceSeq?: number;
    sinceId?: number;
  }): Promise<EventReplayBatchResponse>;
  listen<K extends HarnessEventName>(
    eventName: K,
    handler: (payload: HarnessEventPayload<K>) => void,
  ): Promise<() => void>;
  onTransportResync(
    handler: (reason: TransportResyncReason) => void,
  ): () => void;
}

const globalResyncListeners = new Set<
  (reason: TransportResyncReason) => void
>();

export function subscribeTransportResync(
  handler: (reason: TransportResyncReason) => void,
): () => void {
  globalResyncListeners.add(handler);
  return () => {
    globalResyncListeners.delete(handler);
  };
}

let staleBuild: StaleBuild | null = null;
const staleBuildListeners = new Set<() => void>();

/** The build mismatch found on an event-stream connect, or null while the page is current. */
export function getStaleBuild(): StaleBuild | null {
  return staleBuild;
}

export function subscribeStaleBuild(handler: () => void): () => void {
  staleBuildListeners.add(handler);
  return () => {
    staleBuildListeners.delete(handler);
  };
}

function isErrorClass(val: unknown): val is ErrorClass {
  return val === "user_fixable" || val === "transient" || val === "bug";
}

function asOptionalString(val: unknown): string | null {
  return typeof val === "string" && val.trim().length > 0 ? val.trim() : null;
}

function asOptionalLine(val: unknown): number | null {
  return typeof val === "number" && Number.isFinite(val) && val > 0
    ? Math.trunc(val)
    : null;
}

function parseAppErrorRecord(
  candidate: Record<string, unknown>,
  fallback: string,
  status: number,
): AppErrorPayload {
  const message =
    asOptionalString(candidate.message) ??
    asOptionalString(candidate.detail) ??
    `${fallback} (HTTP ${status})`;
  const detail = asOptionalString(candidate.detail) ?? message;
  const code =
    asOptionalString(candidate.code) ??
    (status === 401 ? "SRV-401" : `SRV-${status}`);
  const errClass: ErrorClass = isErrorClass(candidate.class)
    ? candidate.class
    : status >= 400 && status < 500
      ? "user_fixable"
      : "transient";
  const causes = Array.isArray(candidate.causes)
    ? candidate.causes.filter((c): c is string => typeof c === "string")
    : [];

  return {
    code,
    class: errClass,
    message,
    detail,
    causes,
    runId: asOptionalString(candidate.runId ?? candidate.run_id),
    sourceFile: asOptionalString(candidate.sourceFile ?? candidate.source_file),
    sourceLine: asOptionalLine(candidate.sourceLine ?? candidate.source_line),
    modulePath: asOptionalString(candidate.modulePath ?? candidate.module_path),
  };
}

/**
 * Whether the server refused this page's session rather than the request: 401 for an unknown
 * or expired cookie, 403 with code `forbidden` for a missing or mismatched CSRF token. Other
 * 403s (for example a rejected approval) carry their own error code and are not retried.
 */
async function sessionRefused(resp: Response): Promise<boolean> {
  if (resp.status === 401) return true;
  if (resp.status !== 403) return false;
  try {
    const body = (await resp.clone().json()) as { code?: unknown } | null;
    return body?.code === "forbidden";
  } catch {
    return false;
  }
}

async function readStructuredHttpError(
  resp: Response,
  fallback: string,
): Promise<CommandError> {
  const status = resp.status;
  const raw = await resp.text();
  if (!raw.trim()) {
    return new CommandError(
      {
        code: status === 401 ? "SRV-401" : `SRV-${status}`,
        class: status >= 400 && status < 500 ? "user_fixable" : "transient",
        message: `${fallback} (HTTP ${status})`,
        detail: `${fallback} (HTTP ${status})`,
        causes: [],
        runId: null,
        sourceFile: null,
        sourceLine: null,
        modulePath: null,
      },
      status,
    );
  }

  try {
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    if (
      parsed &&
      typeof parsed === "object" &&
      (typeof parsed.code === "string" || typeof parsed.message === "string")
    ) {
      return new CommandError(
        parseAppErrorRecord(parsed, fallback, status),
        status,
      );
    }
    if (parsed && typeof parsed.error === "object" && parsed.error !== null) {
      return new CommandError(
        parseAppErrorRecord(
          parsed.error as Record<string, unknown>,
          fallback,
          status,
        ),
        status,
      );
    }
    if (typeof parsed?.error === "string" && parsed.error.trim()) {
      const msg = parsed.error.trim();
      return new CommandError(
        {
          code: status === 401 ? "SRV-401" : `SRV-${status}`,
          class: status >= 400 && status < 500 ? "user_fixable" : "transient",
          message: msg,
          detail: msg,
          causes: [],
          runId: null,
          sourceFile: null,
          sourceLine: null,
          modulePath: null,
        },
        status,
      );
    }
  } catch {
    const text = raw.trim();
    return new CommandError(
      {
        code: status === 401 ? "SRV-401" : `SRV-${status}`,
        class: status >= 400 && status < 500 ? "user_fixable" : "transient",
        message: text,
        detail: text,
        causes: [],
        runId: null,
        sourceFile: null,
        sourceLine: null,
        modulePath: null,
      },
      status,
    );
  }

  const text = raw.trim();
  return new CommandError(
    {
      code: status === 401 ? "SRV-401" : `SRV-${status}`,
      class: status >= 400 && status < 500 ? "user_fixable" : "transient",
      message: text,
      detail: text,
      causes: [],
      runId: null,
      sourceFile: null,
      sourceLine: null,
      modulePath: null,
    },
    status,
  );
}

interface ParsedSseFrame {
  id: string | null;
  data: string;
}

function parseSseFrames(
  buffer: string,
  onFrame: (frame: ParsedSseFrame) => void,
): string {
  const normalized = buffer.replace(/\r\n/g, "\n");
  const blocks = normalized.split("\n\n");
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
    if (dataLines.length > 0) {
      onFrame({ id: frameId, data: dataLines.join("\n") });
    }
  }
  return remainder;
}

export function createHttpShellClient(
  options: HttpShellClientOptions = {},
): HttpShellClient {
  const baseUrl = (options.baseUrl ?? "").replace(/\/+$/, "");
  const fetchImpl = options.fetchImpl ?? globalThis.fetch.bind(globalThis);
  const useGlobalBus = options.useGlobalBus ?? options.fetchImpl === undefined;
  const pageBuild = options.pageBuild === undefined ? PAGE_BUILD : options.pageBuild;

  let csrfToken: string | null = null;
  let lanMode: boolean | null = null;
  let pendingSession: Promise<string> | null = null;

  const resyncListeners = new Set<(reason: TransportResyncReason) => void>();
  if (options.onTransportResync) resyncListeners.add(options.onTransportResync);

  const listeners = new Map<
    HarnessEventName,
    Set<(payload: unknown) => void>
  >();
  let streamAbort: AbortController | null = null;
  let retryTimer: ReturnType<typeof setTimeout> | null = null;
  let retryResolve: (() => void) | null = null;
  let streamRunning = false;
  let hasConnectedOnce = false;
  let reconnectAttempt = 0;
  let lastEventId: number | null = null;
  let stoppedAsStale = false;
  let warnedUnknownServerBuild = false;
  const lastSeqByRun = new Map<string, number>();
  /**
   * Runs with a gap replay in flight, and the live events of that run received meanwhile. They
   * are delivered in sequence order once the replay answer has been applied: the answer only holds
   * what the server had when it handled the request, so a run's last events (run:done) can arrive
   * on the stream before it and would otherwise be lost.
   */
  const heldWhileReplaying = new Map<
    string,
    Array<{ eventName: string; payload: unknown; seq: number }>
  >();

  const emitResync = (reason: TransportResyncReason) => {
    for (const cb of resyncListeners) {
      cb(reason);
    }
    if (useGlobalBus) {
      for (const cb of globalResyncListeners) {
        cb(reason);
      }
    }
  };

  /**
   * Compares the server's build with this page's on every stream connect. A mismatch means the
   * server was upgraded under an open page: its responses may no longer match this bundle, so the
   * stream stops and the page asks to be reloaded instead of rendering data it cannot read.
   */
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
    for (const set of listeners.values()) {
      count += set.size;
    }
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
      // ADR-011: the server issues a session when there is none; no access code or link.
      const resp = await fetchImpl(`${baseUrl}/api/auth/session`, {
        method: "GET",
        credentials: "same-origin",
      });

      if (!resp.ok) {
        csrfToken = null;
        throw await readStructuredHttpError(resp, "Session request failed");
      }

      const data = (await resp.json()) as { csrfToken?: unknown; lanMode?: unknown };
      const csrf = typeof data.csrfToken === "string" && data.csrfToken.trim() ? data.csrfToken : null;
      const lan = typeof data.lanMode === "boolean" ? data.lanMode : null;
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

  const postCommandOnce = async (
    command: Command,
    csrf: string,
    options?: CommandOptions,
  ): Promise<Response> =>
    fetchImpl(`${baseUrl}/api/command`, {
      method: "POST",
      credentials: "same-origin",
      keepalive: options?.keepalive === true,
      headers: {
        "Content-Type": "application/json",
        "X-Noexp-Csrf": csrf,
      },
      body: commandBody(command),
    });

  /**
   * Sends one request with this page's session, and once more with a fresh one when the server
   * refused the session: 401 (cookie unknown or expired) or 403 `forbidden` (the cookie is valid
   * but this page's cached CSRF token belongs to an older session, as when another tab sharing
   * the cookie jar was issued a new session). A refusal that persists leaves the token cleared.
   */
  const fetchWithSession = async (
    send: (csrf: string) => Promise<Response>,
  ): Promise<Response> => {
    let resp = await send(await ensureSession(false));
    if (await sessionRefused(resp)) {
      csrfToken = null;
      resp = await send(await ensureSession(true));
      if (await sessionRefused(resp)) csrfToken = null;
    }
    return resp;
  };

  const sendCommand = async <T>(command: Command, options?: CommandOptions): Promise<T> => {
    const resp = await fetchWithSession((csrf) => postCommandOnce(command, csrf, options));

    if (!resp.ok) {
      throw await readStructuredHttpError(resp, `Command ${command.cmd} failed`);
    }

    if (resp.status === 204) {
      return undefined as T;
    }
    const text = await resp.text();
    if (!text.trim()) {
      return undefined as T;
    }
    return JSON.parse(text) as T;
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
    const resp = await fetchWithSession((csrf) =>
      fetchImpl(url, {
        method: "GET",
        credentials: "same-origin",
        headers: { "X-Noexp-Csrf": csrf },
      }),
    );
    if (!resp.ok) {
      throw await readStructuredHttpError(resp, "Event replay failed");
    }
    return (await resp.json()) as EventReplayBatchResponse;
  };

  const deliverParsedEvent = (
    eventName: string,
    payload: unknown,
    fromReplay: boolean,
  ) => {
    const payloadObj =
      payload && typeof payload === "object"
        ? (payload as Record<string, unknown>)
        : null;
    const runId =
      typeof payloadObj?.runId === "string" && payloadObj.runId.length > 0
        ? payloadObj.runId
        : null;
    const seq =
      typeof payloadObj?.seq === "number" &&
      Number.isFinite(payloadObj.seq) &&
      payloadObj.seq > 0
        ? Math.trunc(payloadObj.seq)
        : null;

    if (runId !== null && seq !== null) {
      const lastSeq = lastSeqByRun.get(runId) ?? 0;
      if (seq <= lastSeq) {
        return;
      }
      const held = fromReplay ? undefined : heldWhileReplaying.get(runId);
      if (held) {
        held.push({ eventName, payload, seq });
        return;
      }
      if (!fromReplay && lastSeq > 0 && seq > lastSeq + 1) {
        // Sequence gap detected: request replay instead of ignoring the missing events, and hold
        // this run's live events until the replay has been applied.
        heldWhileReplaying.set(runId, [{ eventName, payload, seq }]);
        const restartRunSequence = () => {
          // The missing events cannot be replayed: the resync re-reads state, and the held live
          // events still reach listeners, starting a new sequence for this run.
          lastSeqByRun.delete(runId);
          emitResync({ kind: "lagged", skipped: seq - lastSeq - 1 });
        };
        void replayEvents({ runId, sinceSeq: lastSeq })
          .then((batch) => {
            if (batch.resyncRequired) {
              restartRunSequence();
              return;
            }
            for (const item of batch.events) {
              if (
                typeof item.streamId === "number" &&
                Number.isFinite(item.streamId) &&
                (lastEventId === null || item.streamId > lastEventId)
              ) {
                lastEventId = Math.trunc(item.streamId);
              }
              deliverParsedEvent(item.event, item.payload, true);
            }
          })
          .catch((err) => {
            logError("transport", "event_replay_request_failed", err, runId);
            restartRunSequence();
          })
          .finally(() => {
            const pending = heldWhileReplaying.get(runId) ?? [];
            heldWhileReplaying.delete(runId);
            pending.sort((a, b) => a.seq - b.seq);
            for (const item of pending) {
              deliverParsedEvent(item.eventName, item.payload, false);
            }
          });
        return;
      }
      lastSeqByRun.set(runId, seq);
    }

    const bucket = listeners.get(eventName as HarnessEventName);
    if (!bucket) return;
    for (const cb of bucket) {
      cb(payload);
    }
  };

  const dispatchEvent = (frame: ParsedSseFrame) => {
    if (frame.id !== null) {
      const parsedId = Number.parseInt(frame.id, 10);
      if (Number.isFinite(parsedId) && parsedId > 0) {
        if (lastEventId !== null && parsedId <= lastEventId) {
          return;
        }
        lastEventId = parsedId;
      }
    }

    let parsed: { event?: string; payload?: unknown };
    try {
      parsed = JSON.parse(frame.data) as { event?: string; payload?: unknown };
    } catch (err) {
      logError("transport", "invalid_event_frame_json", err);
      return;
    }

    if (parsed.event === "system:lagged") {
      const payload = parsed.payload as { skipped?: unknown } | undefined;
      const skipped =
        typeof payload?.skipped === "number" && Number.isFinite(payload.skipped)
          ? Math.max(1, Math.trunc(payload.skipped))
          : 1;
      emitResync({ kind: "lagged", skipped });
      return;
    }

    if (parsed.event === "system:resync") {
      const payload = parsed.payload as { headStreamId?: unknown } | undefined;
      if (
        typeof payload?.headStreamId === "number" &&
        Number.isFinite(payload.headStreamId) &&
        payload.headStreamId >= 0
      ) {
        const head = Math.trunc(payload.headStreamId);
        lastEventId = head > 0 ? head : null;
      } else {
        lastEventId = null;
      }
      lastSeqByRun.clear();
      emitResync({ kind: "lagged", skipped: 1 });
      return;
    }

    if (!parsed.event) return;
    deliverParsedEvent(parsed.event, parsed.payload, false);
  };

  const startEventLoop = () => {
    if (streamRunning || stoppedAsStale) return;
    streamRunning = true;

    const run = async () => {
      let retryDelayMs = 100;
      while (totalListeners() > 0) {
        const controller = new AbortController();
        streamAbort = controller;
        try {
          const csrf = await ensureSession(false);
          const streamHeaders: Record<string, string> = {
            Accept: "text/event-stream",
            "X-Noexp-Csrf": csrf,
          };
          if (lastEventId !== null) {
            streamHeaders["Last-Event-ID"] = String(lastEventId);
          }
          const resp = await fetchImpl(`${baseUrl}/api/events`, {
            method: "GET",
            credentials: "same-origin",
            headers: streamHeaders,
            signal: controller.signal,
          });

          if (await sessionRefused(resp)) {
            // Expired session or a CSRF token from an older one: drop it so the next attempt
            // fetches the session the cookie now holds.
            csrfToken = null;
            throw await readStructuredHttpError(resp, "Event stream session expired");
          }
          if (!resp.ok || !resp.body) {
            throw await readStructuredHttpError(
              resp,
              `Event stream failed with HTTP ${resp.status}`,
            );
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
          if (buffer.trim()) {
            parseSseFrames(`${buffer}\n\n`, dispatchEvent);
          }
        } catch (err) {
          if (controller.signal.aborted || totalListeners() === 0) {
            break;
          }
          logError("transport", "event_stream_interrupted", err);
        } finally {
          if (streamAbort === controller) {
            streamAbort = null;
          }
        }

        if (totalListeners() === 0) break;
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
    const wrapped = handler as (payload: unknown) => void;
    bucket.add(wrapped);
    startEventLoop();

    return () => {
      const current = listeners.get(eventName);
      if (current) {
        current.delete(wrapped);
        if (current.size === 0) {
          listeners.delete(eventName);
        }
      }
      if (totalListeners() === 0) {
        if (streamAbort) {
          streamAbort.abort();
          streamAbort = null;
        }
        wakeRetryLoop();
      }
    };
  };

  const client: HttpShellClient = {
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

  return client;
}

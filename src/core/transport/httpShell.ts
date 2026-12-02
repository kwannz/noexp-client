import type {
  AppErrorPayload,
  Command,
  ErrorClass,
  RunEvent,
} from "@/core/bindings";
import { logError } from "@/core/log";
import type { CommandOptions } from "@/core/transport/types";
import { commandBody } from "@/core/transport/keepalive";

export type HarnessEventName = RunEvent["event"];
export type HarnessEventPayload<K extends HarnessEventName> = Extract<
  RunEvent,
  { event: K }
>["payload"];

export interface AuthRequiredNotice {
  status: number;
  reason: string;
  code: string;
}

export type TransportResyncReason =
  | { kind: "lagged"; skipped: number }
  | { kind: "reconnected"; attempt: number };

export class HttpShellAppError extends Error implements AppErrorPayload {
  readonly code: string;
  readonly class: ErrorClass;
  readonly detail: string;
  readonly causes: string[];
  readonly runId: string | null;
  readonly sourceFile: string | null;
  readonly sourceLine: number | null;
  readonly modulePath: string | null;
  readonly httpStatus: number;

  constructor(payload: AppErrorPayload, httpStatus: number) {
    super(payload.message);
    this.name = "HttpShellAppError";
    this.code = payload.code;
    this.class = payload.class;
    this.detail = payload.detail;
    this.causes = payload.causes;
    this.runId = payload.runId ?? null;
    this.sourceFile = payload.sourceFile ?? null;
    this.sourceLine = payload.sourceLine ?? null;
    this.modulePath = payload.modulePath ?? null;
    this.httpStatus = httpStatus;
  }
}

export interface HttpShellClientOptions {
  baseUrl?: string;
  fetchImpl?: typeof fetch;
  getLocationHref?: () => string | null;
  replaceLocationUrl?: (nextUrl: string) => void;
  onAuthRequired?: (notice: AuthRequiredNotice) => void;
  onTransportResync?: (reason: TransportResyncReason) => void;
  /** When false, skip publishing to module-level global listeners (useful for isolated unit tests). */
  useGlobalBus?: boolean;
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
  exchangeAccessCode(token: string): Promise<string>;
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
  onAuthRequired(handler: (notice: AuthRequiredNotice) => void): () => void;
  onTransportResync(
    handler: (reason: TransportResyncReason) => void,
  ): () => void;
}

const globalAuthListeners = new Set<(notice: AuthRequiredNotice) => void>();
const globalResyncListeners = new Set<
  (reason: TransportResyncReason) => void
>();
let activeDefaultClient: HttpShellClient | null = null;

function subscribeHttpAuthRequired(
  handler: (notice: AuthRequiredNotice) => void,
): () => void {
  globalAuthListeners.add(handler);
  return () => {
    globalAuthListeners.delete(handler);
  };
}

export const subscribeWebAuthRequired = subscribeHttpAuthRequired;

export async function exchangeWebAccessCode(token: string): Promise<string> {
  if (activeDefaultClient) {
    return activeDefaultClient.exchangeAccessCode(token);
  }
  const fallbackClient = createHttpShellClient({ useGlobalBus: true });
  return fallbackClient.exchangeAccessCode(token);
}

export function subscribeTransportResync(
  handler: (reason: TransportResyncReason) => void,
): () => void {
  globalResyncListeners.add(handler);
  return () => {
    globalResyncListeners.delete(handler);
  };
}

interface BootstrapTokenResult {
  token: string | null;
  cleanedUrl: string | null;
}

export function extractBootstrapTokenFromUrl(href: string): BootstrapTokenResult {
  let parsed: URL;
  try {
    parsed = new URL(href);
  } catch {
    return { token: null, cleanedUrl: null };
  }

  for (const key of ["bootstrap_token", "token"]) {
    const fromQuery = parsed.searchParams.get(key);
    if (fromQuery && fromQuery.trim()) {
      parsed.searchParams.delete("bootstrap_token");
      parsed.searchParams.delete("token");
      return { token: fromQuery.trim(), cleanedUrl: parsed.toString() };
    }
  }

  const rawHash = parsed.hash.replace(/^#/, "");
  if (rawHash) {
    const hashParams = new URLSearchParams(
      rawHash.startsWith("?") ? rawHash.slice(1) : rawHash,
    );
    for (const key of ["bootstrap_token", "token"]) {
      const fromHash = hashParams.get(key);
      if (fromHash && fromHash.trim()) {
        hashParams.delete("bootstrap_token");
        hashParams.delete("token");
        const remaining = hashParams.toString();
        parsed.hash = remaining ? `#${remaining}` : "";
        return { token: fromHash.trim(), cleanedUrl: parsed.toString() };
      }
    }
  }

  return { token: null, cleanedUrl: null };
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

async function readStructuredHttpError(
  resp: Response,
  fallback: string,
): Promise<HttpShellAppError> {
  const status = resp.status;
  const raw = await resp.text();
  if (!raw.trim()) {
    return new HttpShellAppError(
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
      return new HttpShellAppError(
        parseAppErrorRecord(parsed, fallback, status),
        status,
      );
    }
    if (parsed && typeof parsed.error === "object" && parsed.error !== null) {
      return new HttpShellAppError(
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
      return new HttpShellAppError(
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
    return new HttpShellAppError(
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
  return new HttpShellAppError(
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
  const getLocationHref =
    options.getLocationHref ??
    (() => (typeof window !== "undefined" ? window.location.href : null));
  const replaceLocationUrl =
    options.replaceLocationUrl ??
    ((nextUrl: string) => {
      if (typeof window !== "undefined" && window.history?.replaceState) {
        window.history.replaceState(null, "", nextUrl);
      }
    });

  let csrfToken: string | null = null;
  let bootstrapAttempted = false;
  let pendingSession: Promise<string> | null = null;
  let authBlocked = false;

  const authListeners = new Set<(notice: AuthRequiredNotice) => void>();
  const resyncListeners = new Set<(reason: TransportResyncReason) => void>();
  if (options.onAuthRequired) authListeners.add(options.onAuthRequired);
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
  const lastSeqByRun = new Map<string, number>();
  const replayInFlightByRun = new Set<string>();

  const emitAuthRequired = (notice: AuthRequiredNotice) => {
    authBlocked = true;
    for (const cb of authListeners) {
      cb(notice);
    }
    if (useGlobalBus) {
      for (const cb of globalAuthListeners) {
        cb(notice);
      }
    }
  };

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

  const exchangeAccessCode = async (rawToken: string): Promise<string> => {
    const token = rawToken.trim();
    if (!token) {
      throw new HttpShellAppError(
        {
          code: "SRV-401",
          class: "user_fixable",
          message: "Access code cannot be empty",
          detail: "Access code cannot be empty",
          causes: [],
          runId: null,
          sourceFile: null,
          sourceLine: null,
          modulePath: null,
        },
        400,
      );
    }

    const resp = await fetchImpl(`${baseUrl}/api/auth/exchange`, {
      method: "POST",
      credentials: "same-origin",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ token }),
    });

    if (!resp.ok) {
      csrfToken = null;
      const err = await readStructuredHttpError(
        resp,
        "Authentication unlock failed",
      );
      if (resp.status === 401) {
        emitAuthRequired({
          status: 401,
          reason: err.message,
          code: err.code,
        });
      }
      throw err;
    }

    const data = (await resp.json()) as { csrfToken?: unknown };
    if (typeof data.csrfToken !== "string" || !data.csrfToken.trim()) {
      csrfToken = null;
      throw new HttpShellAppError(
        {
          code: "SRV-500",
          class: "bug",
          message: "Server auth response omitted csrfToken",
          detail: "Server auth response omitted csrfToken",
          causes: [],
          runId: null,
          sourceFile: null,
          sourceLine: null,
          modulePath: null,
        },
        500,
      );
    }

    csrfToken = data.csrfToken;
    authBlocked = false;
    wakeRetryLoop();
    if (totalListeners() > 0 && !streamRunning) {
      startEventLoop();
    }
    return csrfToken;
  };

  const ensureSession = async (forceRefresh = false): Promise<string> => {
    if (csrfToken && !forceRefresh) return csrfToken;
    if (pendingSession) return pendingSession;

    pendingSession = (async () => {
      let tokenToExchange: string | null = null;
      if (!bootstrapAttempted) {
        bootstrapAttempted = true;
        const href = getLocationHref();
        if (href) {
          const extracted = extractBootstrapTokenFromUrl(href);
          if (extracted.token) {
            tokenToExchange = extracted.token;
            if (extracted.cleanedUrl) {
              replaceLocationUrl(extracted.cleanedUrl);
            }
          }
        }
      }

      const resp = tokenToExchange
        ? await fetchImpl(`${baseUrl}/api/auth/exchange`, {
            method: "POST",
            credentials: "same-origin",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify({ token: tokenToExchange }),
          })
        : await fetchImpl(`${baseUrl}/api/auth/session`, {
            method: "GET",
            credentials: "same-origin",
          });

      if (!resp.ok) {
        csrfToken = null;
        const err = await readStructuredHttpError(
          resp,
          "Authentication session failed",
        );
        if (resp.status === 401) {
          emitAuthRequired({
            status: 401,
            reason: err.message,
            code: err.code,
          });
        }
        throw err;
      }

      const data = (await resp.json()) as { csrfToken?: unknown };
      if (typeof data.csrfToken !== "string" || !data.csrfToken.trim()) {
        csrfToken = null;
        throw new HttpShellAppError(
          {
            code: "SRV-500",
            class: "bug",
            message: "Server auth response omitted csrfToken",
            detail: "Server auth response omitted csrfToken",
            causes: [],
            runId: null,
            sourceFile: null,
            sourceLine: null,
            modulePath: null,
          },
          500,
        );
      }
      csrfToken = data.csrfToken;
      authBlocked = false;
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

  const sendCommand = async <T>(command: Command, options?: CommandOptions): Promise<T> => {
    let csrf = await ensureSession(false);
    let resp = await postCommandOnce(command, csrf, options);

    if (resp.status === 401) {
      csrfToken = null;
      csrf = await ensureSession(true);
      resp = await postCommandOnce(command, csrf, options);
    }

    if (!resp.ok) {
      const err = await readStructuredHttpError(
        resp,
        `Command ${command.cmd} failed`,
      );
      if (resp.status === 401) {
        csrfToken = null;
        emitAuthRequired({
          status: 401,
          reason: err.message,
          code: err.code,
        });
      }
      throw err;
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
    let csrf = await ensureSession(false);
    let resp = await fetchImpl(url, {
      method: "GET",
      credentials: "same-origin",
      headers: { "X-Noexp-Csrf": csrf },
    });
    if (resp.status === 401) {
      csrfToken = null;
      csrf = await ensureSession(true);
      resp = await fetchImpl(url, {
        method: "GET",
        credentials: "same-origin",
        headers: { "X-Noexp-Csrf": csrf },
      });
    }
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
      if (!fromReplay && lastSeq > 0 && seq > lastSeq + 1) {
        // Sequence gap detected: request replay instead of ignoring the missing events.
        if (!replayInFlightByRun.has(runId)) {
          replayInFlightByRun.add(runId);
          void replayEvents({ runId, sinceSeq: lastSeq })
            .then((batch) => {
              if (batch.resyncRequired) {
                emitResync({ kind: "lagged", skipped: seq - lastSeq - 1 });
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
    if (streamRunning) return;
    streamRunning = true;

    const run = async () => {
      let retryDelayMs = 100;
      while (totalListeners() > 0) {
        if (authBlocked) {
          break;
        }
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

          if (resp.status === 401) {
            csrfToken = null;
            const err = await readStructuredHttpError(
              resp,
              "Event stream unauthorized",
            );
            emitAuthRequired({
              status: 401,
              reason: err.message,
              code: err.code,
            });
            break;
          }
          if (!resp.ok || !resp.body) {
            throw await readStructuredHttpError(
              resp,
              `Event stream failed with HTTP ${resp.status}`,
            );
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
          if (controller.signal.aborted || totalListeners() === 0 || authBlocked) {
            break;
          }
          logError("transport", "event_stream_interrupted", err);
        } finally {
          if (streamAbort === controller) {
            streamAbort = null;
          }
        }

        if (totalListeners() === 0 || authBlocked) break;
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
    exchangeAccessCode,
    sendCommand,
    replayEvents,
    listen,
    onAuthRequired(handler) {
      authListeners.add(handler);
      return () => {
        authListeners.delete(handler);
      };
    },
    onTransportResync(handler) {
      resyncListeners.add(handler);
      return () => {
        resyncListeners.delete(handler);
      };
    },
  };

  if (useGlobalBus) {
    activeDefaultClient = client;
  }

  return client;
}

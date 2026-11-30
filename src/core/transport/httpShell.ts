import type { Command, HarnessEvent } from "@/core/bindings";

export type HarnessEventName = HarnessEvent["event"];
export type HarnessEventPayload<K extends HarnessEventName> = Extract<
  HarnessEvent,
  { event: K }
>["payload"];

export interface HttpShellClientOptions {
  baseUrl?: string;
  fetchImpl?: typeof fetch;
  getLocationHref?: () => string | null;
  replaceLocationUrl?: (nextUrl: string) => void;
}

export interface HttpShellClient {
  ensureSession(forceRefresh?: boolean): Promise<string>;
  sendCommand<T>(command: Command): Promise<T>;
  listen<K extends HarnessEventName>(
    eventName: K,
    handler: (payload: HarnessEventPayload<K>) => void,
  ): Promise<() => void>;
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

async function readErrorMessage(resp: Response, fallback: string): Promise<string> {
  const raw = await resp.text();
  if (!raw.trim()) return `${fallback} (HTTP ${resp.status})`;
  try {
    const parsed = JSON.parse(raw) as {
      error?: string | { message?: string };
      message?: string;
    };
    if (typeof parsed.error === "string" && parsed.error.trim()) {
      return parsed.error.trim();
    }
    if (
      parsed.error &&
      typeof parsed.error === "object" &&
      typeof parsed.error.message === "string" &&
      parsed.error.message.trim()
    ) {
      return parsed.error.message.trim();
    }
    if (typeof parsed.message === "string" && parsed.message.trim()) {
      return parsed.message.trim();
    }
  } catch {
    return raw.trim();
  }
  return raw.trim();
}

function parseSseFrames(
  buffer: string,
  onData: (jsonText: string) => void,
): string {
  const normalized = buffer.replace(/\r\n/g, "\n");
  const blocks = normalized.split("\n\n");
  const remainder = blocks.pop() ?? "";
  for (const block of blocks) {
    const dataLines: string[] = [];
    for (const line of block.split("\n")) {
      if (line.startsWith("data:")) {
        dataLines.push(line.slice(5).trimStart());
      }
    }
    if (dataLines.length > 0) {
      onData(dataLines.join("\n"));
    }
  }
  return remainder;
}

export function createHttpShellClient(
  options: HttpShellClientOptions = {},
): HttpShellClient {
  const baseUrl = (options.baseUrl ?? "").replace(/\/+$/, "");
  const fetchImpl = options.fetchImpl ?? globalThis.fetch.bind(globalThis);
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

  const listeners = new Map<
    HarnessEventName,
    Set<(payload: unknown) => void>
  >();
  let streamAbort: AbortController | null = null;
  let retryTimer: ReturnType<typeof setTimeout> | null = null;
  let retryResolve: (() => void) | null = null;
  let streamRunning = false;

  const totalListeners = (): number => {
    let count = 0;
    for (const set of listeners.values()) {
      count += set.size;
    }
    return count;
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
        throw new Error(
          await readErrorMessage(resp, "Authentication session failed"),
        );
      }

      const data = (await resp.json()) as { csrfToken?: unknown };
      if (typeof data.csrfToken !== "string" || !data.csrfToken.trim()) {
        csrfToken = null;
        throw new Error("Server auth response omitted csrfToken");
      }
      csrfToken = data.csrfToken;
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
  ): Promise<Response> =>
    fetchImpl(`${baseUrl}/api/command`, {
      method: "POST",
      credentials: "same-origin",
      headers: {
        "Content-Type": "application/json",
        "X-Noexp-Csrf": csrf,
      },
      body: JSON.stringify(command),
    });

  const sendCommand = async <T>(command: Command): Promise<T> => {
    let csrf = await ensureSession(false);
    let resp = await postCommandOnce(command, csrf);

    if (resp.status === 401) {
      csrfToken = null;
      csrf = await ensureSession(true);
      resp = await postCommandOnce(command, csrf);
    }

    if (!resp.ok) {
      throw new Error(
        await readErrorMessage(resp, `Command ${command.cmd} failed`),
      );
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

  const dispatchEvent = (rawJson: string) => {
    let parsed: HarnessEvent;
    try {
      parsed = JSON.parse(rawJson) as HarnessEvent;
    } catch (err) {
      console.error("[noexp/transport] invalid event frame JSON:", err);
      return;
    }
    const bucket = listeners.get(parsed.event);
    if (!bucket) return;
    for (const cb of bucket) {
      cb(parsed.payload);
    }
  };

  const startEventLoop = () => {
    if (streamRunning) return;
    streamRunning = true;

    const run = async () => {
      let retryDelayMs = 500;
      while (totalListeners() > 0) {
        const controller = new AbortController();
        streamAbort = controller;
        try {
          const csrf = await ensureSession(false);
          const resp = await fetchImpl(`${baseUrl}/api/events`, {
            method: "GET",
            credentials: "same-origin",
            headers: {
              Accept: "text/event-stream",
              "X-Noexp-Csrf": csrf,
            },
            signal: controller.signal,
          });

          if (resp.status === 401) {
            csrfToken = null;
            throw new Error("Event stream unauthorized (401)");
          }
          if (!resp.ok || !resp.body) {
            throw new Error(
              `Event stream failed with HTTP ${resp.status}`,
            );
          }

          retryDelayMs = 500;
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
          console.error("[noexp/transport] event stream interrupted:", err);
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
        if (retryTimer !== null) {
          clearTimeout(retryTimer);
          retryTimer = null;
        }
        if (retryResolve) {
          const done = retryResolve;
          retryResolve = null;
          done();
        }
      }
    };
  };

  return {
    ensureSession,
    sendCommand,
    listen,
  };
}

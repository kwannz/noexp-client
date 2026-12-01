// Minimal re-implementation of the frontend's HTTP transport (src/core/transport/httpShell.ts):
// POST /api/auth/exchange -> HttpOnly cookie + csrfToken, POST /api/command with X-Noexp-Csrf,
// GET /api/events as a fetch-style SSE stream. Uses node:http so every header can be forged.
import http from "node:http";
import { performance } from "node:perf_hooks";

const now = () => performance.now();
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const TERMINAL_PHASES = new Set(["completed", "cancelled", "failed"]);

/** One raw HTTP exchange. `headers` are sent exactly as given (Host included when present). */
export function rawRequest(port, { method = "GET", path = "/", headers = {}, body = null, timeoutMs = 30_000 }) {
  return new Promise((resolve, reject) => {
    const payload = body === null ? null : Buffer.from(typeof body === "string" ? body : JSON.stringify(body));
    const h = { host: `127.0.0.1:${port}`, ...headers };
    if (payload) {
      h["content-type"] = h["content-type"] ?? "application/json";
      h["content-length"] = String(payload.length);
    }
    const t0 = now();
    const req = http.request({ host: "127.0.0.1", port, method, path, headers: h, agent: false }, (res) => {
      if (String(res.headers["content-type"] ?? "").includes("text/event-stream")) {
        // An accepted event stream never ends; the status line is all a probe needs.
        resolve({ status: res.statusCode, headers: res.headers, text: "", json: null, ms: now() - t0 });
        req.destroy();
        return;
      }
      const parts = [];
      res.on("data", (c) => parts.push(c));
      res.on("end", () => {
        const text = Buffer.concat(parts).toString("utf8");
        let json = null;
        try {
          json = text ? JSON.parse(text) : null;
        } catch {
          json = null;
        }
        resolve({ status: res.statusCode, headers: res.headers, text, json, ms: now() - t0 });
      });
    });
    req.setTimeout(timeoutMs, () => req.destroy(new Error(`request timeout after ${timeoutMs}ms`)));
    req.on("error", reject);
    if (payload) req.write(payload);
    req.end();
  });
}

export class CommandError extends Error {
  constructor(cmd, res) {
    super(`command ${cmd} failed: HTTP ${res.status} ${res.text.slice(0, 300)}`);
    this.status = res.status;
    this.body = res.json ?? res.text;
  }
}

export class ShellClient {
  constructor(port, testGatewayAddress) {
    this.port = port;
    this.testGatewayAddress = testGatewayAddress;
    this.origin = `http://127.0.0.1:${port}`;
    this.cookie = null;
    this.sessionId = null;
    this.csrf = null;
    this.events = [];
    this.lagged = [];
    this.waiters = new Set();
    this.streamReq = null;
    this.streamOpen = false;
    this.responseBodies = [];
    this.keepAlive = new http.Agent({ keepAlive: true, maxSockets: 8 });
  }

  /** Exchanges the one-time bootstrap token (or the access code) for a session. */
  async exchange(token) {
    const res = await rawRequest(this.port, {
      method: "POST",
      path: "/api/auth/exchange",
      headers: { origin: this.origin },
      body: { token },
    });
    if (res.status === 200) {
      const setCookie = (res.headers["set-cookie"] ?? []).join("; ");
      const cookie = setCookie.split(";", 1)[0];
      const separator = cookie.indexOf("=");
      this.sessionId = separator > 0 ? cookie.slice(separator + 1) : null;
      this.cookie = this.sessionId ? cookie : null;
      this.cookieAttributes = setCookie;
      this.csrf = res.json?.csrfToken ?? null;
    }
    return res;
  }

  authHeaders() {
    return { cookie: this.cookie, "x-noexp-csrf": this.csrf, origin: this.origin };
  }

  /** Sends one Command exactly as the frontend does; returns the parsed JSON value. */
  async command(cmd, args) {
    const res = await this.commandRaw(cmd, args);
    if (res.status < 200 || res.status >= 300) throw new CommandError(cmd, res);
    return res.json;
  }

  commandRaw(cmd, args, extraHeaders = {}) {
    const body = args === undefined ? { cmd } : { cmd, args };
    return new Promise((resolve, reject) => {
      const payload = Buffer.from(JSON.stringify(body));
      const t0 = now();
      const req = http.request(
        {
          host: "127.0.0.1",
          port: this.port,
          method: "POST",
          path: "/api/command",
          agent: this.keepAlive,
          headers: {
            host: `127.0.0.1:${this.port}`,
            "content-type": "application/json",
            "content-length": String(payload.length),
            ...this.authHeaders(),
            ...extraHeaders,
          },
        },
        (res) => {
          const parts = [];
          res.on("data", (c) => parts.push(c));
          res.on("end", () => {
            const text = Buffer.concat(parts).toString("utf8");
            let json = null;
            try {
              json = text ? JSON.parse(text) : null;
            } catch {
              json = null;
            }
            if (text.length < 20_000) this.responseBodies.push(text);
            resolve({ status: res.statusCode, headers: res.headers, text, json, ms: now() - t0 });
          });
        },
      );
      req.on("error", reject);
      req.end(payload);
    });
  }

  /** Opens GET /api/events and records every frame with its arrival time. */
  openEvents() {
    return new Promise((resolve, reject) => {
      const req = http.request(
        {
          host: "127.0.0.1",
          port: this.port,
          method: "GET",
          path: "/api/events",
          agent: false,
          headers: { host: `127.0.0.1:${this.port}`, accept: "text/event-stream", ...this.authHeaders() },
        },
        (res) => {
          if (res.statusCode !== 200) {
            res.resume();
            reject(new Error(`event stream HTTP ${res.statusCode}`));
            return;
          }
          this.streamOpen = true;
          res.socket?.setNoDelay(true);
          let buffer = "";
          let resolved = false;
          res.setEncoding("utf8");
          res.on("data", (chunk) => {
            const t = now();
            buffer += chunk;
            let idx = buffer.indexOf("\n\n");
            while (idx !== -1) {
              const block = buffer.slice(0, idx);
              buffer = buffer.slice(idx + 2);
              this.onFrame(block, t);
              idx = buffer.indexOf("\n\n");
            }
            if (!resolved) {
              resolved = true;
              resolve();
            }
          });
          res.on("close", () => {
            this.streamOpen = false;
          });
        },
      );
      req.on("error", (err) => {
        this.streamOpen = false;
        reject(err);
      });
      req.end();
      this.streamReq = req;
    });
  }

  onFrame(block, t) {
    const data = block
      .split("\n")
      .filter((l) => l.startsWith("data:"))
      .map((l) => l.slice(5).trimStart())
      .join("\n");
    if (!data) return;
    let parsed;
    try {
      parsed = JSON.parse(data);
    } catch {
      return;
    }
    if (parsed.event === "system:lagged") {
      this.lagged.push({ t, skipped: parsed.payload?.skipped ?? null });
      return;
    }
    const ev = { t, event: parsed.event, payload: parsed.payload ?? {} };
    this.events.push(ev);
    for (const w of [...this.waiters]) {
      if (w.pred(ev)) {
        this.waiters.delete(w);
        clearTimeout(w.timer);
        w.resolve(ev);
      }
    }
  }

  /** Resolves with the first future-or-past event matching `pred`, or null after `timeoutMs`. */
  waitFor(pred, timeoutMs) {
    const past = this.events.find(pred);
    if (past) return Promise.resolve(past);
    return new Promise((resolve) => {
      const w = { pred, resolve, timer: null };
      w.timer = setTimeout(() => {
        this.waiters.delete(w);
        resolve(null);
      }, timeoutMs);
      this.waiters.add(w);
    });
  }

  runEvents(runId) {
    return this.events.filter((e) => e.payload?.runId === runId);
  }

  static isTerminal(ev) {
    return (
      ev.event === "run:done" ||
      (ev.event === "run:error" && ev.payload.terminal === true) ||
      (ev.event === "run:phase" && TERMINAL_PHASES.has(ev.payload.phase))
    );
  }

  waitTerminal(runId, timeoutMs) {
    return this.waitFor((e) => e.payload?.runId === runId && ShellClient.isTerminal(e), timeoutMs);
  }

  async send(conversationId, content, { model = null, parentId = null, enableThinking = false, reasoningEffort = null } = {}) {
    const tSend = now();
    const res = await this.commandRaw("send_message", {
      req: {
        conversationId,
        parentId,
        content,
        model,
        skillId: null,
        attachments: [],
        enableThinking,
        ...(reasoningEffort && { reasoningEffort }),
        enableBrowser: false,
      },
    });
    return { tSend, tAck: now(), status: res.status, started: res.status === 200 ? res.json : null, error: res.status === 200 ? null : (res.json ?? res.text) };
  }

  /** Drops the event stream without closing the session (used to simulate a network gap). */
  dropEvents() {
    try {
      this.streamReq?.destroy();
    } catch {
      // stream already closed
    }
    this.streamOpen = false;
  }

  close() {
    try {
      this.streamReq?.destroy();
    } catch {
      // stream already closed
    }
    this.keepAlive.destroy();
    for (const w of this.waiters) {
      clearTimeout(w.timer);
      w.resolve(null);
    }
    this.waiters.clear();
  }
}

/**
 * Summarises everything a run emitted: terminal counts, the delta text, and a compact
 * event sequence such as `phase:streaming delta×3 attempt_reset phase:failed`.
 */
export function summariseRun(client, runId) {
  const evs = client.runEvents(runId);
  const out = {
    eventCount: evs.length,
    terminalPhases: [],
    doneEvents: 0,
    terminalErrors: [],
    nonTerminalErrors: [],
    attemptResets: 0,
    deltaEvents: 0,
    deltaText: "",
    textSinceLastReset: "",
    tFirstDelta: null,
    tLastDelta: null,
    tFirstTerminal: null,
    eventsAfterFirstTerminal: 0,
    sequence: "",
  };
  const seq = [];
  const push = (label) => {
    const last = seq[seq.length - 1];
    if (last && last.label === label) last.n += 1;
    else seq.push({ label, n: 1 });
  };
  for (const e of evs) {
    const p = e.payload;
    if (out.tFirstTerminal !== null) out.eventsAfterFirstTerminal += 1;
    if (e.event === "run:delta") {
      out.deltaEvents += 1;
      out.deltaText += p.delta ?? "";
      out.textSinceLastReset += p.delta ?? "";
      if (out.tFirstDelta === null) out.tFirstDelta = e.t;
      out.tLastDelta = e.t;
      push("delta");
    } else if (e.event === "run:phase") {
      push(`phase:${p.phase}`);
      if (TERMINAL_PHASES.has(p.phase)) out.terminalPhases.push(p.phase);
    } else if (e.event === "run:done") {
      out.doneEvents += 1;
      push("done");
    } else if (e.event === "run:error") {
      const item = { message: p.message, errorCode: p.errorCode ?? null, retryAttempt: p.retryAttempt ?? null };
      if (p.terminal) out.terminalErrors.push(item);
      else out.nonTerminalErrors.push(item);
      push(p.terminal ? "error(terminal)" : "error(retrying)");
    } else if (e.event === "run:attempt_reset") {
      out.attemptResets += 1;
      out.textSinceLastReset = "";
      push("attempt_reset");
    } else {
      push(e.event);
    }
    if (out.tFirstTerminal === null && ShellClient.isTerminal(e)) out.tFirstTerminal = e.t;
  }
  out.sequence = seq.map((s) => (s.n > 1 ? `${s.label}×${s.n}` : s.label)).join(" ");
  // A run has exactly one terminal state when it reports one terminal phase and at most the one
  // matching outcome event (done for completed, terminal error for failed, neither for cancelled).
  const phase = out.terminalPhases[0] ?? null;
  const outcomes = out.doneEvents + out.terminalErrors.length;
  out.terminalStateCount = Math.max(out.terminalPhases.length, outcomes);
  out.exactlyOneTerminal =
    out.terminalPhases.length === 1 &&
    ((phase === "completed" && out.doneEvents === 1 && out.terminalErrors.length === 0) ||
      (phase === "failed" && out.doneEvents === 0 && out.terminalErrors.length === 1) ||
      (phase === "cancelled" && out.doneEvents === 0 && out.terminalErrors.length <= 1));
  out.terminalDescription = `terminal phases=[${out.terminalPhases.join(",")}] done=${out.doneEvents} terminalErrors=${out.terminalErrors.length}`;
  return out;
}

/** Reads the stored assistant message of a run back through get_conversation_tree. */
export async function readAssistant(client, conversationId, assistantMessageId) {
  const tree = await client.command("get_conversation_tree", { conversationId });
  const node = tree.nodes?.[assistantMessageId] ?? null;
  return { tree, content: node ? node.content : null, activePath: tree.activePath ?? [] };
}

export function percentile(values, p) {
  if (!values.length) return null;
  const s = [...values].sort((a, b) => a - b);
  const idx = Math.min(s.length - 1, Math.ceil((p / 100) * s.length) - 1);
  return s[Math.max(0, idx)];
}

/** Starts a session against a freshly started server and points it at the fake gateway. */
export async function connect(server, gatewayBaseUrl) {
  const client = new ShellClient(server.port, server.testGatewayAddress);
  const ex = await client.exchange(server.bootstrapToken);
  if (ex.status !== 200 || !client.cookie || !client.csrf) {
    throw new Error(`bootstrap exchange failed: HTTP ${ex.status} ${ex.text.slice(0, 200)}`);
  }
  await client.openEvents();
  if (gatewayBaseUrl) await pointAtGateway(client, gatewayBaseUrl);
  return client;
}

/** Enables HTTP Responses on the isolated fixture selected when the real server started. */
export async function pointAtGateway(client, gatewayBaseUrl) {
  if (gatewayBaseUrl !== `http://${client.testGatewayAddress}/v1`) {
    throw new Error("The requested gateway must be the server's explicit loopback Responses fixture");
  }
  const cfg = await client.command("get_config");
  return client.command("save_config", {
    config: { ...cfg, gatewayTransport: "http", apiKey: "loopback-only-bench-token", hasApiKey: true },
  });
}

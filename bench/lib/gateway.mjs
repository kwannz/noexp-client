// Isolated HTTP Responses gateway for the test-only model peer.
// Loopback only. Every request is recorded. Routing: the last user message of a chat
// request may carry a `[[tag]]`; the handler registered for that tag decides the reply.
import http from "node:http";
import { performance } from "node:perf_hooks";

export const BENCH_MODEL = "gpt-6.1-terra";
export const BENCH_BASE_URL = "https://ai.noexp.net/v1";
// Context window NOEXP publishes for its GPT-6 text models (https://ai.noexp.net/docs/).
// The model directory itself carries no window, so the product must report this figure.
export const PUBLISHED_GPT6_CONTEXT_WINDOW = 1_050_000;
// The live NOEXP directory as observed on 2026-12-02 (GW-MODELS): seven GPT-6 text models and
// three image models. The product offers the text models and never the image ones.
export const LIVE_TEXT_MODELS = ["gpt-6-luna", "gpt-6.1-terra", "gpt-6-sol", "gpt-6.1-sol", "gpt-6.2-sol", "gpt-6.2-astra", "gpt-6-astra"];
export const LIVE_IMAGE_MODELS = ["gpt-image-2", "gpt-image-2.6-flare", "gpt-image-2.6-sunburst"];

/** One `GET /v1/models` entry in the exact shape the NOEXP gateway sends: no window, limits or prices. */
export function directoryEntry(id, displayName = id) {
  return { id, object: "model", created: 1767225600, owned_by: "noexp", type: "model", display_name: displayName };
}

const now = () => performance.now();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Mirrors the product's own heuristic (kernel::estimate_tokens): ASCII/4 + 1 per non-ASCII char. */
export function estimateTokens(text) {
  const t = String(text ?? "").trim();
  if (!t) return 0;
  let ascii = 0;
  let other = 0;
  for (const ch of t) {
    if (ch.codePointAt(0) < 128) ascii += 1;
    else other += 1;
  }
  return Math.max(1, Math.ceil(ascii / 4) + other);
}

function messageText(content) {
  if (typeof content === "string") return content;
  if (Array.isArray(content)) {
    return content.map((p) => (typeof p === "string" ? p : (p?.text ?? ""))).join("");
  }
  return "";
}

function lastUserText(body) {
  const msgs = Array.isArray(body?.messages) ? body.messages : [];
  for (let i = msgs.length - 1; i >= 0; i -= 1) {
    if (msgs[i]?.role === "user") return messageText(msgs[i].content);
  }
  return "";
}

/**
 * Reply script fields (all optional):
 *   status, headers, firstByteDelayMs, chunks[], chunkDelayMs, yieldEvery,
 *   pauseBeforeChunk ({ index, resume } waits for a signal before writing the selected chunk),
 *   malformedAfter (insert a non-JSON `data:` line after N chunks), stallAfter (hang after N chunks),
 *   hang (accept, never answer), jsonBody (send a plain JSON body with `status`),
 *   rawBody (send raw text), toolCalls[{id,name,arguments}], usage (false to omit).
 */
/** `models` lists the directory; generation accepts any of them (default: Terra only). */
export async function createGateway({ models = [BENCH_MODEL] } = {}) {
  const requests = [];
  const model = BENCH_MODEL;
  const handlers = new Map();
  const openSockets = new Set();
  const state = { lastTools: null, captureText: false };
  // A compaction summary request (CTX-SUM-01) is answered in the template the client checks
  // for, so an untagged default does not count as a summary that skipped the template.
  let defaultHandler = (rec) => rec.summaryRequest
    ? { chunks: ["## Goal\n- BENCH-DEFAULT-SUMMARY\n\n## Original Request\n- BENCH-DEFAULT-SUMMARY"] }
    : { chunks: ["BENCH-DEFAULT-REPLY (untagged request)"] };

  const server = http.createServer((req, res) => {
    const rec = {
      index: requests.length,
      method: req.method,
      path: req.url,
      pathname: new URL(req.url, "http://127.0.0.1").pathname,
      headers: { ...req.headers },
      tArrive: now(),
      tBodyDone: null,
      tFirstByte: null,
      tFirstContent: null,
      tEnd: null,
      tClientClosed: null,
      tLastContent: null,
      kind: null,
      bodySize: 0,
      body: null,
      tag: null,
      stream: null,
      model: null,
      messageCount: null,
      lastUserPreview: null,
      status: null,
      chunksWritten: 0,
      chunkWriteTimes: [],
      sentText: "",
      completed: false,
    };
    requests.push(rec);
    const parts = [];
    req.on("data", (c) => {
      parts.push(c);
      rec.bodySize += c.length;
    });
    res.on("close", () => {
      if (!rec.completed) rec.tClientClosed = now();
    });
    req.on("end", () => {
      rec.tBodyDone = now();
      const raw = Buffer.concat(parts).toString("utf8");
      try {
        rec.body = raw ? JSON.parse(raw) : null;
      } catch {
        rec.body = null;
      }
      respond(req, res, rec).catch(() => {
        try {
          res.destroy();
        } catch {
          // socket already gone
        }
      });
    });
  });
  server.on("connection", (sock) => {
    sock.setNoDelay(true);
    openSockets.add(sock);
    sock.on("close", () => openSockets.delete(sock));
  });

  async function respond(req, res, rec) {
    if (req.method === "GET" && rec.pathname === "/v1/responses") {
      rec.kind = "unsupported_upgrade";
      rec.status = 405;
      res.writeHead(405, { "content-type": "application/json", allow: "POST" });
      res.end(JSON.stringify({ error: { message: "This HTTP-only gateway requires POST" } }));
      rec.completed = true;
      rec.tEnd = now();
      return;
    }
    if (req.method === "GET" && rec.pathname === "/v1/models") {
      const h = handlers.get("__models__");
      const script = h ? await h(rec) : null;
      if (script?.status && script.status !== 200) {
        rec.status = script.status;
        res.writeHead(script.status, { "content-type": "text/plain" });
        res.end(script.rawBody ?? "");
      } else {
        rec.status = 200;
        res.writeHead(200, { "content-type": "application/json" });
        res.end(JSON.stringify(script?.jsonBody ?? {
          object: "list", data: models.map((id) => directoryEntry(id)),
        }));
      }
      rec.completed = true;
      rec.tEnd = now();
      return;
    }

    if (rec.pathname.startsWith("/v1/") && rec.pathname !== "/v1/responses") {
      rec.kind = "unsupported_model_api";
      rec.status = 404;
      res.writeHead(404, { "content-type": "application/json" });
      res.end(JSON.stringify({ error: { message: "Unsupported model endpoint" } }));
      rec.completed = true;
      rec.tEnd = now();
      return;
    }
    if (rec.pathname !== "/v1/responses") {
      // Anything else (for example a telemetry upload) is acknowledged and recorded.
      rec.kind = "other";
      rec.rawBodyPreview = JSON.stringify(rec.body ?? null).slice(0, 300);
      rec.otherBody = rec.body;
      rec.body = null;
      rec.status = 200;
      res.writeHead(200, { "content-type": "application/json" });
      res.end('{"ok":true}');
      rec.completed = true;
      rec.tEnd = now();
      return;
    }
    const request = rec.body ?? {};
    const validInput = Array.isArray(request.input);
    // Measure what reached the socket before any scripted error, delay or cancellation.
    // JSON preserves function arguments, content parts, tool schemas and their framing.
    rec.estimatedInputTokens = validInput ? estimateTokens(JSON.stringify({
      instructions: request.instructions, input: request.input, tools: request.tools,
    })) : null;
    if (req.method !== "POST" || !models.includes(request.model) || !validInput) {
      rec.status = 400;
      res.writeHead(400, { "content-type": "application/json" });
      res.end(JSON.stringify({ error: { message: "Expected a terra Responses request with input items" } }));
      rec.completed = true;
      rec.tEnd = now();
      return;
    }
    const messages = [];
    if (request.instructions) messages.push({ role: "system", content: request.instructions });
    for (const item of request.input) {
      if (item.type === "function_call_output") messages.push({ role: "tool", tool_call_id: item.call_id, content: item.output });
      else if (item.role) messages.push({ role: item.role, content: item.content });
    }
    const body = { ...request, messages };
    rec.summaryRequest = typeof request.instructions === "string" &&
      request.instructions.startsWith("You are a context summarization assistant.");
    rec.stream = body.stream === true;
    rec.model = body.model ?? null;
    rec.messageCount = Array.isArray(body.messages) ? body.messages.length : null;
    const userText = lastUserText(body);
    rec.lastUserPreview = userText.slice(0, 80);
    rec.lastUserChars = userText.length;
    if (Array.isArray(body.tools) && body.tools.length) state.lastTools = body.tools;
    if (state.captureText && Array.isArray(body.messages)) {
      // Tool results and the system prompt are what second-wave scenarios assert on.
      rec.toolMessages = body.messages.filter((mm) => mm.role === "tool").map((mm) => ({ id: mm.tool_call_id ?? null, content: messageText(mm.content).slice(0, 6000) }));
      const sys = body.messages.find((mm) => mm.role === "system");
      rec.systemText = sys ? messageText(sys.content).slice(0, 20000) : "";
      rec.firstUserText = messageText(body.messages.find((mm) => mm.role === "user")?.content ?? "").slice(0, 4000);
      rec.allText = body.messages.length <= 400 ? body.messages.map((mm) => messageText(mm.content)).join("\n\u0000") : "";
      if (rec.allText.length > 3_000_000) rec.allText = rec.allText.slice(0, 3_000_000);
    }
    rec.toolNames = Array.isArray(body.tools) ? body.tools.map((t) => t?.function?.name ?? t?.name ?? "?") : [];
    if (Array.isArray(body.messages) && body.messages.length <= 60) {
      rec.messagesDigest = body.messages.map((mm) => `${mm.role}:${messageText(mm.content).length}`);
    }
    // `[[tag]]` routes only short live messages (a summarisation request quotes old turns and
    // their tags); `[[@tag]]` routes wherever it appears (delegated briefs are long).
    const sticky = /\[\[@([A-Za-z0-9_.-]+)\]\]/.exec(userText);
    const m = sticky ?? (userText.length <= 400 ? /\[\[([A-Za-z0-9_.-]+)\]\]/.exec(userText) : null);
    rec.tag = m ? m[1] : null;
    rec.lastUserText = userText.length <= 8000 ? userText : `${userText.slice(0, 8000)}…`;
    if (state.captureText) rec.messages = messages.map((m) => ({ role: m.role, content: messageText(m.content) }));
    const handler = (rec.tag && handlers.get(rec.tag)) || defaultHandler;
    const seq = requests.filter((r) => r.tag === rec.tag && r.index <= rec.index && r.stream !== null).length - 1;
    const script = (await handler(rec, seq)) ?? {};
    // Bodies can be megabytes; keep only what the report needs.
    rec.body = null;
    delete rec.messages;

    if (script.hang) return; // accept the connection and never answer
    if (script.firstByteDelayMs) await sleep(script.firstByteDelayMs);
    if (res.destroyed) return;

    const status = script.status ?? 200;
    rec.status = status;
    if (script.jsonBody !== undefined || script.rawBody !== undefined || status !== 200) {
      const payload =
        script.rawBody !== undefined
          ? script.rawBody
          : JSON.stringify(script.jsonBody ?? { error: { message: `bench status ${status}`, type: "bench_error" } });
      res.writeHead(status, {
        "content-type": script.rawBody !== undefined ? "text/plain" : "application/json",
        ...(script.headers ?? {}),
      });
      rec.tFirstByte = now();
      res.end(payload);
      rec.completed = true;
      rec.tEnd = now();
      return;
    }

    const chunks = script.chunks ?? ["ok"];
    const fullText = chunks.join("");
    const responseId = `resp_bench_${rec.index}`;
    const messageId = `msg_bench_${rec.index}`;
    const textPart = { type: "output_text", text: fullText, annotations: [] };
    const message = { type: "message", id: messageId, role: "assistant", status: "completed", content: [textPart] };
    const calls = (script.toolCalls ?? []).map((call, i) => ({
      type: "function_call", id: `fc_bench_${rec.index}_${i}`, call_id: call.id,
      name: call.name, arguments: call.arguments, status: "completed",
    }));
    const inputTokens = rec.estimatedInputTokens;
    const outputTokens = estimateTokens(fullText);
    const response = {
      object: "response", id: responseId, created_at: Math.floor(Date.now() / 1000), model: rec.model ?? model,
      status: "completed", output: [message, ...calls], error: null, incomplete_details: null,
      ...(script.usage === false ? {} : { usage: script.usage ?? { input_tokens: inputTokens,
        output_tokens: outputTokens, total_tokens: inputTokens + outputTokens } }),
    };
    if (!rec.stream) {
      res.writeHead(200, { "content-type": "application/json" });
      rec.tFirstContent = rec.tFirstByte = now();
      res.end(JSON.stringify(response));
      rec.completed = true;
      rec.tEnd = now();
      return;
    }
    res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache", ...(script.headers ?? {}) });
    let seqNo = 0;
    const write = (type, fields) => {
      if (rec.tFirstByte === null) rec.tFirstByte = now();
      res.write(`event: ${type}\ndata: ${JSON.stringify({ type, sequence_number: seqNo++, ...fields })}\n\n`);
    };
    const textIndex = { item_id: messageId, output_index: 0, content_index: 0 };
    write("response.created", { response: { ...response, status: "in_progress", output: [] } });
    write("response.output_item.added", { output_index: 0, item: { ...message, status: "in_progress", content: [] } });
    write("response.content_part.added", { ...textIndex, part: { ...textPart, text: "" } });
    for (let i = 0; i < chunks.length; i++) {
      if (script.pauseBeforeChunk?.index === i) await script.pauseBeforeChunk.resume;
      if (res.destroyed) return;
      if (script.malformedAfter === i) res.write('event: response.output_text.delta\ndata: {"type":\n\n');
      if (script.stallAfter === i) return;
      if (i > 0 && script.chunkDelayMs) await sleep(script.chunkDelayMs);
      else if (script.yieldEvery && i % script.yieldEvery === 0) await new Promise((resolve) => setImmediate(resolve));
      const timestamp = now();
      if (rec.tFirstContent === null) rec.tFirstContent = timestamp;
      if (chunks.length <= 400) rec.chunkWriteTimes.push(timestamp);
      write("response.output_text.delta", { ...textIndex, delta: chunks[i] });
      rec.chunksWritten++;
      rec.sentText += chunks[i];
    }
    if (script.stallAfter === chunks.length) return;
    rec.tLastContent = now();
    write("response.output_text.done", { ...textIndex, text: fullText });
    write("response.content_part.done", { ...textIndex, part: textPart });
    write("response.output_item.done", { output_index: 0, item: message });
    for (const [index, call] of calls.entries()) {
      const output_index = index + 1;
      write("response.output_item.added", { output_index, item: { ...call, status: "in_progress", arguments: "" } });
      write("response.function_call_arguments.delta", { output_index, item_id: call.id, delta: call.arguments });
      write("response.function_call_arguments.done", { output_index, item_id: call.id, arguments: call.arguments });
      write("response.output_item.done", { output_index, item: call });
    }
    write("response.completed", { response });
    res.end();
    rec.completed = true;
    rec.tEnd = now();
  }

  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const port = server.address().port;

  return {
    port,
    baseUrl: `http://127.0.0.1:${port}/v1`,
    requests,
    state,
    /** Register the reply script for requests whose last user message contains `[[tag]]`. */
    on(tag, handler) {
      handlers.set(tag, typeof handler === "function" ? handler : () => handler);
    },
    setDefault(handler) {
      defaultHandler = typeof handler === "function" ? handler : () => handler;
    },
    byTag(tag) {
      return requests.filter((r) => r.tag === tag);
    },
    chatRequests() {
      return requests.filter((r) => r.stream !== null);
    },
    async close() {
      for (const s of openSockets) s.destroy();
      await new Promise((r) => server.close(r));
    },
  };
}

// Scripted fake model gateway (OpenAI-compatible, plus a minimal Anthropic /v1/messages).
// Loopback only. Every request is recorded. Routing: the last user message of a chat
// request may carry a `[[tag]]`; the handler registered for that tag decides the reply.
import http from "node:http";
import { performance } from "node:perf_hooks";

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

function promptTokens(body) {
  const msgs = Array.isArray(body?.messages) ? body.messages : [];
  let total = estimateTokens(typeof body?.system === "string" ? body.system : "");
  for (const m of msgs) total += 4 + estimateTokens(messageText(m.content));
  return total;
}

const openAiChunk = (delta, finish = null) =>
  `data: ${JSON.stringify({
    id: "chatcmpl-bench",
    object: "chat.completion.chunk",
    created: 0,
    model: "bench",
    choices: [{ index: 0, delta, finish_reason: finish }],
  })}\n\n`;

/**
 * Reply script fields (all optional):
 *   status, headers, firstByteDelayMs, chunks[], chunkDelayMs, yieldEvery,
 *   malformedAfter (insert a non-JSON `data:` line after N chunks), stallAfter (hang after N chunks),
 *   hang (accept, never answer), jsonBody (send a plain JSON body with `status`),
 *   rawBody (send raw text), toolCalls[{id,name,arguments}], usage (false to omit).
 */
export async function createGateway() {
  const requests = [];
  const handlers = new Map();
  const openSockets = new Set();
  const state = { lastTools: null, captureText: false };
  let defaultHandler = () => ({ chunks: ["BENCH-DEFAULT-REPLY (untagged request)"] });

  const server = http.createServer((req, res) => {
    const rec = {
      index: requests.length,
      method: req.method,
      path: req.url,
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
    const url = new URL(req.url, "http://127.0.0.1");
    if (req.method === "GET" && url.pathname.endsWith("/models")) {
      const h = handlers.get("__models__");
      const script = h ? await h(rec) : null;
      if (script?.status && script.status !== 200) {
        rec.status = script.status;
        res.writeHead(script.status, { "content-type": "text/plain" });
        res.end(script.rawBody ?? "");
      } else {
        rec.status = 200;
        res.writeHead(200, { "content-type": "application/json" });
        res.end(
          JSON.stringify({
            object: "list",
            data: [
              { id: "bench-model", object: "model", owned_by: "bench" },
              { id: "gpt-4.1", object: "model", owned_by: "openai" },
            ],
          }),
        );
      }
      rec.completed = true;
      rec.tEnd = now();
      return;
    }

    if (!/\/(chat\/completions|messages)$/.test(url.pathname)) {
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
    const isAnthropic = url.pathname.endsWith("/messages");
    const body = rec.body ?? {};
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
    const handler = (rec.tag && handlers.get(rec.tag)) || defaultHandler;
    const seq = requests.filter((r) => r.tag === rec.tag && r.index <= rec.index && r.stream !== null).length - 1;
    const script = (await handler(rec, seq)) ?? {};
    // Bodies can be megabytes; keep only what the report needs.
    rec.body = null;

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
    if (!rec.stream && !isAnthropic) {
      res.writeHead(200, { "content-type": "application/json" });
      rec.tFirstByte = now();
      rec.tFirstContent = rec.tFirstByte;
      res.end(
        JSON.stringify({
          id: "chatcmpl-bench",
          object: "chat.completion",
          choices: [{ index: 0, message: { role: "assistant", content: fullText }, finish_reason: "stop" }],
          usage: {
            prompt_tokens: promptTokens(body),
            completion_tokens: estimateTokens(fullText),
            total_tokens: promptTokens(body) + estimateTokens(fullText),
          },
        }),
      );
      rec.sentText = fullText;
      rec.completed = true;
      rec.tEnd = now();
      return;
    }

    res.writeHead(200, {
      "content-type": "text/event-stream",
      "cache-control": "no-cache",
      connection: "keep-alive",
      ...(script.headers ?? {}),
    });
    res.flushHeaders();
    rec.tFirstByte = now();
    const write = (s) => {
      if (!res.destroyed && !res.writableEnded) res.write(s);
    };
    if (isAnthropic) {
      write(`event: message_start\ndata: ${JSON.stringify({ type: "message_start", message: { id: "msg_bench", type: "message", role: "assistant", content: [], model: "bench", usage: { input_tokens: promptTokens(body), output_tokens: 0 } } })}\n\n`);
      write(`event: content_block_start\ndata: ${JSON.stringify({ type: "content_block_start", index: 0, content_block: { type: "text", text: "" } })}\n\n`);
    } else {
      write(openAiChunk({ role: "assistant", content: "" }));
    }

    const yieldEvery = script.yieldEvery ?? 0;
    for (let i = 0; i < chunks.length; i += 1) {
      if (res.destroyed) return;
      if (script.malformedAfter === i) write(`data: {"choices":[{"delta":{"content":"BROKEN\n\n`);
      if (script.stallAfter === i) return; // keep the socket open, send nothing more
      if (i > 0 && script.chunkDelayMs) await sleep(script.chunkDelayMs);
      else if (yieldEvery && i % yieldEvery === 0) await new Promise((r) => setImmediate(r));
      const t = now();
      if (rec.tFirstContent === null) rec.tFirstContent = t;
      if (chunks.length <= 400) rec.chunkWriteTimes.push(t);
      if (isAnthropic) {
        write(`event: content_block_delta\ndata: ${JSON.stringify({ type: "content_block_delta", index: 0, delta: { type: "text_delta", text: chunks[i] } })}\n\n`);
      } else {
        write(openAiChunk({ content: chunks[i] }));
      }
      rec.chunksWritten += 1;
      rec.sentText += chunks[i];
    }
    if (script.stallAfter === chunks.length) return;
    rec.tLastContent = now();

    const usage = {
      prompt_tokens: promptTokens(body),
      completion_tokens: estimateTokens(fullText),
    };
    usage.total_tokens = usage.prompt_tokens + usage.completion_tokens;
    if (isAnthropic) {
      write(`event: content_block_stop\ndata: ${JSON.stringify({ type: "content_block_stop", index: 0 })}\n\n`);
      write(`event: message_delta\ndata: ${JSON.stringify({ type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { output_tokens: usage.completion_tokens } })}\n\n`);
      write(`event: message_stop\ndata: ${JSON.stringify({ type: "message_stop" })}\n\n`);
    } else {
      const calls = script.toolCalls ?? [];
      if (calls.length) {
        write(
          openAiChunk({
            tool_calls: calls.map((c, idx) => ({
              index: idx,
              id: c.id,
              type: "function",
              function: { name: c.name, arguments: c.arguments },
            })),
          }),
        );
      }
      write(openAiChunk({}, calls.length ? "tool_calls" : "stop"));
      if (script.usage !== false) {
        write(`data: ${JSON.stringify({ id: "chatcmpl-bench", object: "chat.completion.chunk", choices: [], usage })}\n\n`);
      }
      write("data: [DONE]\n\n");
    }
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

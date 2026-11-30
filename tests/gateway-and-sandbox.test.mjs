import test from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import path from "node:path";
import { rm } from "node:fs/promises";
import { build, createServer } from "vite";

const outDir = path.resolve(".test-cache");

async function loadModules() {
  for (const name of ["gateway", "markdown", "tauri"]) {
    await build({
      configFile: false,
      logLevel: "silent",
      resolve: { alias: { "@": path.resolve("src") } },
      build: {
        outDir,
        emptyOutDir: name === "gateway",
        ssr: true,
        rollupOptions: {
          input: path.resolve(`src/lib/${name}.ts`),
          output: { format: "es", entryFileNames: `${name}.mjs` },
        },
      },
    });
  }
  const gateway = await import(path.join(outDir, "gateway.mjs"));
  const markdown = await import(path.join(outDir, "markdown.mjs"));
  const tauri = await import(path.join(outDir, "tauri.mjs"));
  return { gateway, markdown, tauri };
}

const { gateway, markdown, tauri } = await loadModules();

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("URL resolution matches Rust backend semantics", () => {
  assert.equal(
    gateway.resolveModelsUrl("https://ai.noexp.net"),
    "https://ai.noexp.net/v1/models",
  );
  assert.equal(
    gateway.resolveModelsUrl("https://ai.noexp.net/v1/"),
    "https://ai.noexp.net/v1/models",
  );
  assert.equal(
    gateway.resolveModelsUrl("https://ai.noexp.net/v1/chat/completions"),
    "https://ai.noexp.net/v1/models",
  );
  assert.equal(
    gateway.resolveModelsUrl("https://api.anthropic.com/v1/messages"),
    "https://api.anthropic.com/v1/models",
  );
  assert.equal(
    gateway.resolveOpenAiChatUrl("https://ai.noexp.net/v1"),
    "https://ai.noexp.net/v1/chat/completions",
  );
  assert.equal(
    gateway.resolveOpenAiChatUrl("https://ai.noexp.net"),
    "https://ai.noexp.net/v1/chat/completions",
  );
  assert.equal(
    gateway.resolveClaudeMessagesUrl("https://api.anthropic.com/v1"),
    "https://api.anthropic.com/v1/messages",
  );
  assert.equal(
    gateway.shouldUseNativeClaudeApi(
      "https://api.anthropic.com/v1",
      "claude-sonnet-4",
    ),
    true,
  );
  assert.equal(
    gateway.shouldUseNativeClaudeApi(
      "https://ai.noexp.net/v1",
      "claude-sonnet-4",
    ),
    false,
  );
  assert.equal(
    gateway.shouldUseNativeClaudeApi(
      "https://proxy.example/v1/messages",
      "any-model",
    ),
    true,
  );
  assert.equal(gateway.isLocalGatewayUrl("http://localhost:11434/v1"), true);
  assert.equal(gateway.isLocalGatewayUrl("http://127.0.0.1:8080/v1"), true);
  assert.equal(gateway.isLocalGatewayUrl("https://api.openai.com/v1"), false);
});

test("ThinkStreamParser handles split tag boundaries and unclosed tags", () => {
  const p = new gateway.ThinkStreamParser();
  const chunks = ["Pre ", "<th", "ink>step 1 ", "step 2</th", "ink>Final answer"];
  let r = "";
  let c = "";
  for (const ch of chunks) {
    const out = p.push(ch);
    r += out.reasoning;
    c += out.content;
  }
  const f = p.flush();
  r += f.reasoning;
  c += f.content;
  assert.equal(r, "step 1 step 2");
  assert.equal(c, "Pre Final answer");

  const p2 = new gateway.ThinkStreamParser();
  const o1 = p2.push("Hello <th");
  const o2 = p2.flush();
  assert.equal(o1.content + o2.content, "Hello <th");
});

test("Artifact extraction & sandbox bridge injection preserve WebGL HTML and compile React TSX", () => {
  const md = [
    "Here is v1:",
    "```html",
    '<!doctype html><html><head><title>3D Shenron Scene</title></head><body><canvas id="gl"></canvas></body></html>',
    "```",
    "And v2:",
    "```tsx",
    'import React, { useState } from "react";\nexport default function DragonControls() { const [n, setN] = useState(7); return <button onClick={() => setN(n+1)}>{n}</button>; }',
    "```",
  ].join("\n");

  const all = markdown.extractPreviewableArtifacts(md, "m1");
  assert.equal(all.length, 2);
  assert.equal(all[0].title, "3D Shenron Scene");
  assert.equal(all[1].title, "DragonControls (TSX)");
  assert.equal(
    markdown.extractLatestPreviewableArtifact(md, "m1")?.title,
    "DragonControls (TSX)",
  );

  const htmlDoc = markdown.buildArtifactSrcDoc("html", all[0].code, "dark");
  assert.match(htmlDoc, /data-prism-bridge="1"/);
  assert.match(htmlDoc, /prism:theme/);
  assert.match(htmlDoc, /prism:resize/);
  assert.match(htmlDoc, /webglcontextlost/);
  assert.match(htmlDoc, /<canvas id="gl"><\/canvas>/);

  const reactDoc = markdown.buildArtifactSrcDoc("tsx", all[1].code, "light");
  assert.match(reactDoc, /data-prism-theme="light"/);
  assert.match(reactDoc, /__mountOffline/);
  assert.doesNotMatch(reactDoc, /JSX Compile Error/);

  const badReactDoc = markdown.buildArtifactSrcDoc(
    "tsx",
    "export default function Broken( { return <div>; }",
    "dark",
  );
  assert.match(badReactDoc, /JSX Compile Error/);
  assert.match(badReactDoc, /console\.error\(/);
});

test("Real HTTP gateway integration: /v1/models, OpenAI SSE + stream_options retry, Anthropic SSE, and AbortController", async () => {
  let streamOptionsRejectedOnce = false;
  const server = http.createServer(async (req, res) => {
    const chunks = [];
    for await (const c of req) chunks.push(c);
    const bodyStr = Buffer.concat(chunks).toString("utf8");

    if (req.url === "/v1/models" && req.method === "GET") {
      if (req.headers.authorization !== "Bearer sk-test-live") {
        res.writeHead(401, { "Content-Type": "application/json" });
        res.end(JSON.stringify({ error: { message: "Invalid API key" } }));
        return;
      }
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(
        JSON.stringify({
          data: [{ id: "gpt-6-luna" }, { id: "claude-sonnet-4" }],
        }),
      );
      return;
    }

    if (req.url === "/v1/chat/completions" && req.method === "POST") {
      const body = JSON.parse(bodyStr);
      if (body.stream_options && !streamOptionsRejectedOnce) {
        streamOptionsRejectedOnce = true;
        res.writeHead(400, { "Content-Type": "application/json" });
        res.end(
          JSON.stringify({ error: { message: "Unknown field: stream_options" } }),
        );
        return;
      }
      res.writeHead(200, { "Content-Type": "text/event-stream" });
      res.write(
        `data: ${JSON.stringify({ choices: [{ delta: { reasoning_content: "Planning 3D mesh. " } }] })}\n\n`,
      );
      res.write(
        `data: ${JSON.stringify({ choices: [{ delta: { content: "<think>Check WebGL.</think>Hello " } }] })}\n\n`,
      );
      res.write(
        `data: ${JSON.stringify({ choices: [{ delta: { content: "Shenron!" } }], usage: { prompt_tokens: 42, completion_tokens: 18 } })}\n\n`,
      );
      res.write("data: [DONE]\n\n");
      res.end();
      return;
    }

    if (req.url === "/v1/messages" && req.method === "POST") {
      assert.equal(req.headers["x-api-key"], "sk-ant-test");
      res.writeHead(200, { "Content-Type": "text/event-stream" });
      res.write(
        `data: ${JSON.stringify({ type: "message_start", message: { usage: { input_tokens: 30 } } })}\n\n`,
      );
      res.write(
        `data: ${JSON.stringify({ type: "content_block_delta", delta: { type: "thinking_delta", thinking: "Deep thought" } })}\n\n`,
      );
      res.write(
        `data: ${JSON.stringify({ type: "content_block_delta", delta: { type: "text_delta", text: "Claude live reply" } })}\n\n`,
      );
      res.write(
        `data: ${JSON.stringify({ type: "message_delta", usage: { output_tokens: 12 } })}\n\n`,
      );
      res.end();
      return;
    }

    res.writeHead(404);
    res.end();
  });

  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const baseUrl = `http://127.0.0.1:${port}/v1`;

  try {
    const cfg = {
      gatewayBaseUrl: baseUrl,
      apiKey: "sk-test-live",
      globalUserRules: "",
      balanceUsd: 10,
      defaultModel: "gpt-6-luna",
      maxSelfHealRetries: 1,
    };
    const { models } = await gateway.fetchGatewayModels(cfg, [], {
      proxyEndpoint: null,
    });
    assert.deepEqual(
      models.map((m) => m.id),
      ["gpt-6-luna", "claude-sonnet-4"],
    );

    await assert.rejects(
      gateway.fetchGatewayModels({ ...cfg, apiKey: "wrong" }, [], {
        proxyEndpoint: null,
      }),
      /HTTP 401: Invalid API key/,
    );

    let reasoning = "";
    let content = "";
    const res = await gateway.streamGatewayChat({
      config: cfg,
      modelId: "gpt-6-luna",
      systemPrompt: gateway.buildSystemPrompt({
        globalUserRules: "",
        preset: null,
        rollingSummary: null,
      }),
      historyNodes: [
        {
          id: "u1",
          conversationId: "c1",
          parentId: null,
          childrenIds: [],
          activeChildId: null,
          role: "user",
          model: null,
          content: "Hi",
          reasoning: null,
          mutedFromContext: false,
          attachments: [],
          tokenUsage: null,
          createdAt: new Date().toISOString(),
        },
      ],
      enableThinking: true,
      signal: new AbortController().signal,
      proxyEndpoint: null,
      onReasoning: (d) => {
        reasoning += d;
      },
      onDelta: (d) => {
        content += d;
      },
    });
    assert.equal(streamOptionsRejectedOnce, true);
    assert.equal(reasoning, "Planning 3D mesh. Check WebGL.");
    assert.equal(content, "Hello Shenron!");
    assert.equal(res.promptTokens, 42);
    assert.equal(res.completionTokens, 18);

    let claudeReason = "";
    let claudeText = "";
    const claudeRes = await gateway.streamGatewayChat({
      config: {
        ...cfg,
        gatewayBaseUrl: `http://127.0.0.1:${port}/v1/messages`,
        apiKey: "sk-ant-test",
      },
      modelId: "claude-sonnet-4",
      systemPrompt: "sys",
      historyNodes: [
        {
          id: "u2",
          conversationId: "c1",
          parentId: null,
          childrenIds: [],
          activeChildId: null,
          role: "user",
          model: null,
          content: "Hi Claude",
          reasoning: null,
          mutedFromContext: false,
          attachments: [],
          tokenUsage: null,
          createdAt: new Date().toISOString(),
        },
      ],
      enableThinking: true,
      signal: new AbortController().signal,
      proxyEndpoint: null,
      onReasoning: (d) => {
        claudeReason += d;
      },
      onDelta: (d) => {
        claudeText += d;
      },
    });
    assert.equal(claudeReason, "Deep thought");
    assert.equal(claudeText, "Claude live reply");
    assert.equal(claudeRes.promptTokens, 30);
    assert.equal(claudeRes.completionTokens, 12);
  } finally {
    server.close();
  }
});

test("Gateway error payloads in HTTP 200 JSON, raw text JSON, OpenAI SSE, Anthropic SSE, and role alternation", async () => {
  let receivedClaudeRoles = null;
  const server = http.createServer(async (req, res) => {
    const chunks = [];
    for await (const c of req) chunks.push(c);
    const bodyStr = Buffer.concat(chunks).toString("utf8");

    if (req.url === "/err-json/v1/chat/completions") {
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ error: { message: "Insufficient quota" } }));
      return;
    }
    if (req.url === "/err-raw/v1/chat/completions") {
      res.writeHead(200, { "Content-Type": "text/plain" });
      res.end(JSON.stringify({ error: { message: "Raw JSON error body" } }));
      return;
    }
    if (req.url === "/err-sse/v1/chat/completions") {
      res.writeHead(200, { "Content-Type": "text/event-stream" });
      res.write(
        `data: ${JSON.stringify({ error: { message: "Stream rate limit" } })}\n\n`,
      );
      res.end();
      return;
    }
    if (req.url === "/err-claude/v1/messages") {
      res.writeHead(200, { "Content-Type": "text/event-stream" });
      res.write(
        `data: ${JSON.stringify({ type: "error", error: { type: "overloaded_error", message: "Anthropic overloaded" } })}\n\n`,
      );
      res.end();
      return;
    }
    if (req.url === "/ok-claude/v1/messages") {
      const parsed = JSON.parse(bodyStr);
      receivedClaudeRoles = parsed.messages.map((m) => m.role);
      res.writeHead(200, { "Content-Type": "text/event-stream" });
      res.write(
        `data: ${JSON.stringify({ type: "content_block_delta", delta: { type: "text_delta", text: "Merged OK" } })}\n\n`,
      );
      res.end();
      return;
    }
    res.writeHead(404);
    res.end();
  });

  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const baseNode = {
    id: "u1",
    conversationId: "c1",
    parentId: null,
    childrenIds: [],
    activeChildId: null,
    role: "user",
    model: null,
    content: "Hi",
    reasoning: null,
    mutedFromContext: false,
    attachments: [],
    tokenUsage: null,
    createdAt: new Date().toISOString(),
  };

  try {
    const mkCfg = (subpath, model = "gpt-4.1") => ({
      gatewayBaseUrl: `http://127.0.0.1:${port}${subpath}`,
      apiKey: "sk-test",
      globalUserRules: "",
      balanceUsd: 10,
      defaultModel: model,
      maxSelfHealRetries: 0,
    });

    await assert.rejects(
      gateway.streamGatewayChat({
        config: mkCfg("/err-json/v1"),
        modelId: "gpt-4.1",
        systemPrompt: "sys",
        historyNodes: [baseNode],
        enableThinking: false,
        signal: new AbortController().signal,
        proxyEndpoint: null,
        onReasoning: () => {},
        onDelta: () => {},
      }),
      /Insufficient quota/,
    );

    await assert.rejects(
      gateway.streamGatewayChat({
        config: mkCfg("/err-raw/v1"),
        modelId: "gpt-4.1",
        systemPrompt: "sys",
        historyNodes: [baseNode],
        enableThinking: false,
        signal: new AbortController().signal,
        proxyEndpoint: null,
        onReasoning: () => {},
        onDelta: () => {},
      }),
      /Raw JSON error body/,
    );

    await assert.rejects(
      gateway.streamGatewayChat({
        config: mkCfg("/err-sse/v1"),
        modelId: "gpt-4.1",
        systemPrompt: "sys",
        historyNodes: [baseNode],
        enableThinking: false,
        signal: new AbortController().signal,
        proxyEndpoint: null,
        onReasoning: () => {},
        onDelta: () => {},
      }),
      /Stream rate limit/,
    );

    await assert.rejects(
      gateway.streamGatewayChat({
        config: mkCfg("/err-claude/v1/messages", "claude-sonnet-4"),
        modelId: "claude-sonnet-4",
        systemPrompt: "sys",
        historyNodes: [baseNode],
        enableThinking: false,
        signal: new AbortController().signal,
        proxyEndpoint: null,
        onReasoning: () => {},
        onDelta: () => {},
      }),
      /Anthropic overloaded/,
    );

    // Consecutive user turns (e.g. muted assistant between them) merge cleanly for Anthropic
    const mergedRes = await gateway.streamGatewayChat({
      config: mkCfg("/ok-claude/v1/messages", "claude-sonnet-4"),
      modelId: "claude-sonnet-4",
      systemPrompt: "sys",
      historyNodes: [
        { ...baseNode, id: "u1", content: "First part" },
        { ...baseNode, id: "a1", role: "assistant", content: "Muted reply", mutedFromContext: true },
        { ...baseNode, id: "u2", content: "Second part" },
      ],
      enableThinking: false,
      signal: new AbortController().signal,
      proxyEndpoint: null,
      onReasoning: () => {},
      onDelta: () => {},
    });
    assert.equal(mergedRes.content, "Merged OK");
    assert.deepEqual(receivedClaudeRoles, ["user"]);
  } finally {
    server.close();
  }
});

test("Vite /api/gateway-proxy handles mid-stream upstream reset without ERR_HTTP_HEADERS_SENT or hanging", async () => {
  const upstream = http.createServer((_req, res) => {
    res.writeHead(200, { "Content-Type": "text/event-stream" });
    res.write(
      `data: ${JSON.stringify({ choices: [{ delta: { content: "partial " } }] })}\n\n`,
    );
    setTimeout(() => {
      res.socket?.destroy();
    }, 35);
  });
  await new Promise((resolve) => upstream.listen(0, "127.0.0.1", resolve));
  const upPort = upstream.address().port;

  let unhandled = null;
  const onRejection = (err) => {
    unhandled = err;
  };
  process.on("unhandledRejection", onRejection);

  const vite = await createServer({
    server: { host: "127.0.0.1", port: 0, strictPort: false },
    logLevel: "silent",
  });
  await vite.listen();
  const vitePort = vite.httpServer.address().port;

  try {
    const res = await fetch(`http://127.0.0.1:${vitePort}/api/gateway-proxy`, {
      method: "POST",
      headers: {
        "x-prism-target-url": `http://127.0.0.1:${upPort}/v1/chat/completions`,
        "content-type": "application/json",
      },
      body: JSON.stringify({ model: "gpt-4.1", messages: [], stream: true }),
    });
    assert.equal(res.status, 200);
    const body = await res.text();
    assert.match(body, /"partial "/);
    assert.match(body, /Gateway stream interrupted/);
    await new Promise((r) => setTimeout(r, 40));
    assert.equal(unhandled, null);
  } finally {
    process.off("unhandledRejection", onRejection);
    await vite.close();
    upstream.close();
  }
});

test("Web IPC sendMessage defers failure events past RunStartedResponse and cancelRun targets exact conversation & preserves partial text", async () => {
  // 1) Missing API key on remote gateway must resolve sendMessage BEFORE firing failed/error
  await tauri.ipc.saveConfig({
    gatewayBaseUrl: "https://api.openai.com/v1",
    apiKey: "",
    globalUserRules: "",
    balanceUsd: 10,
    defaultModel: "gpt-4.1",
    maxSelfHealRetries: 0,
  });

  const convA = await tauri.ipc.createConversation({ title: "Conv A", model: "gpt-4.1" });
  const order = [];
  let doneFailed;
  const failedP = new Promise((r) => {
    doneFailed = r;
  });
  const unPhase1 = await tauri.ipc.listen("harness:phase", (ev) => {
    if (ev.conversationId === convA.id) {
      order.push(`phase:${ev.phase}`);
      if (ev.phase === "failed") doneFailed();
    }
  });
  const unErr1 = await tauri.ipc.listen("harness:error", (ev) => {
    if (ev.conversationId === convA.id) {
      order.push(`error:${ev.terminal}`);
    }
  });

  const started1 = await tauri.ipc.sendMessage({
    conversationId: convA.id,
    parentId: null,
    content: "test missing key",
    model: "gpt-4.1",
    presetId: null,
    attachments: [],
    enableThinking: false,
    enableBrowser: false,
  });
  order.push("sendMessage_resolved");
  await failedP;
  unPhase1();
  unErr1();

  assert.equal(order[0], "sendMessage_resolved");
  assert.ok(order.includes("phase:failed"));
  assert.ok(order.includes("error:true"));
  assert.ok(started1.runId.startsWith("run-"));

  // 2) Mid-stream cancelRun on a non-first conversation emits exact conversationId/messageId and keeps partial content
  let upstreamAborted = false;
  const slowServer = http.createServer((req, res) => {
    if (req.url === "/v1/chat/completions") {
      res.writeHead(200, { "Content-Type": "text/event-stream" });
      res.write(
        `data: ${JSON.stringify({ choices: [{ delta: { content: "Halfway " } }] })}\n\n`,
      );
      req.on("close", () => {
        upstreamAborted = true;
      });
      const timer = setTimeout(() => {
        if (!res.writableEnded) {
          res.write(
            `data: ${JSON.stringify({ choices: [{ delta: { content: "should-not-arrive" } }] })}\n\n`,
          );
          res.end();
        }
      }, 5000);
      res.on("close", () => clearTimeout(timer));
      return;
    }
    res.writeHead(404);
    res.end();
  });

  await new Promise((resolve) => slowServer.listen(0, "127.0.0.1", resolve));
  const { port } = slowServer.address();

  try {
    await tauri.ipc.saveConfig({
      gatewayBaseUrl: `http://127.0.0.1:${port}/v1`,
      apiKey: "",
      globalUserRules: "",
      balanceUsd: 10,
      defaultModel: "gpt-4.1",
      maxSelfHealRetries: 0,
    });

    const convB = await tauri.ipc.createConversation({ title: "Conv B (older)", model: "gpt-4.1" });
    // Create a newer conversation so convB is NOT conversations[0]
    await tauri.ipc.createConversation({ title: "Conv C (newest)", model: "gpt-4.1" });

    let gotFirstDelta;
    const firstDeltaP = new Promise((r) => {
      gotFirstDelta = r;
    });
    let cancelledEvent = null;

    const unDelta = await tauri.ipc.listen("harness:delta", (ev) => {
      if (ev.conversationId === convB.id && ev.delta.includes("Halfway")) {
        gotFirstDelta();
      }
    });
    const unPhase2 = await tauri.ipc.listen("harness:phase", (ev) => {
      if (ev.phase === "cancelled") {
        cancelledEvent = ev;
      }
    });

    const started2 = await tauri.ipc.sendMessage({
      conversationId: convB.id,
      parentId: null,
      content: "stream slowly",
      model: "gpt-4.1",
      presetId: null,
      attachments: [],
      enableThinking: false,
      enableBrowser: false,
    });

    await firstDeltaP;
    const cancelledOk = await tauri.ipc.cancelRun(started2.runId);
    assert.equal(cancelledOk, true);
    await new Promise((r) => setTimeout(r, 60));

    unDelta();
    unPhase2();

    assert.ok(cancelledEvent);
    assert.equal(cancelledEvent.conversationId, convB.id);
    assert.equal(cancelledEvent.messageId, started2.assistantMessageId);
    assert.equal(upstreamAborted, true);

    const treeAfter = await tauri.ipc.getConversationTree(convB.id);
    assert.equal(treeAfter.nodes[started2.assistantMessageId].content, "Halfway ");
  } finally {
    slowServer.close();
  }
});

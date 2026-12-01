import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { rm } from "node:fs/promises";
import { build } from "vite";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-artifact-sandbox");

async function buildAndImport(relInput, outName) {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.resolve(relInput),
        output: { format: "es", entryFileNames: outName },
      },
    },
  });
  return import(`${path.join(outDir, outName)}?t=${Date.now()}`);
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("Artifact extraction & sandbox bridge injection preserve WebGL HTML and compile React TSX", async () => {
  const markdown = await buildAndImport("src/core/markdown.ts", "markdown.mjs");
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

test("[A-01] [T-06] [R-12] browser-mode backend files src/lib/tauri.ts and src/lib/gateway.ts are deleted", () => {
  assert.equal(
    fs.existsSync(path.join(rootDir, "src/lib/tauri.ts")),
    false,
    "src/lib/tauri.ts browser-mode backend must be deleted",
  );
  assert.equal(
    fs.existsSync(path.join(rootDir, "src/lib/gateway.ts")),
    false,
    "src/lib/gateway.ts browser-mode backend must be deleted",
  );
});

test("[A-01] thin HTTP shell transport handles token exchange, refresh session, CSRF commands, and SSE event stream", async () => {
  const httpShell = await buildAndImport(
    "src/core/transport/httpShell.ts",
    "httpShell.mjs",
  );
  const transport = await buildAndImport(
    "src/core/transport/index.ts",
    "transport.mjs",
  );

  // URL helper & preview sandbox URL resolution
  assert.equal(transport.isLocalGatewayUrl("http://localhost:11434/v1"), true);
  assert.equal(transport.isLocalGatewayUrl("http://127.0.0.1:8080/v1"), true);
  assert.equal(transport.isLocalGatewayUrl("https://api.openai.com/v1"), false);

  assert.equal(
    transport.getPreviewSandboxUrl({ isTauri: false, platform: "MacIntel" }),
    "/__preview_sandbox",
  );
  assert.equal(
    transport.getPreviewSandboxUrl({ isTauri: true, platform: "MacIntel" }),
    "noexp-preview://localhost/sandbox",
  );
  assert.equal(
    transport.getPreviewSandboxUrl({ isTauri: true, platform: "Win32" }),
    "http://noexp-preview.localhost/sandbox",
  );

  // Spin up a real local HTTP server speaking the Stage 2B shell contract
  let cookieJar = "";
  let exchangeCount = 0;
  let sessionCount = 0;
  const receivedCommands = [];
  let sseRes = null;

  const server = http.createServer(async (req, res) => {
    const chunks = [];
    for await (const c of req) chunks.push(c);
    const bodyText = Buffer.concat(chunks).toString("utf8");

    if (req.url === "/api/auth/exchange" && req.method === "POST") {
      exchangeCount += 1;
      const body = JSON.parse(bodyText);
      if (body.token !== "one-time-secret") {
        res.writeHead(401, { "Content-Type": "application/json" });
        res.end(JSON.stringify({ error: "invalid bootstrap token" }));
        return;
      }
      res.writeHead(200, {
        "Content-Type": "application/json",
        "Set-Cookie": "noexp_session=sess-123; HttpOnly; SameSite=Strict; Path=/",
      });
      res.end(JSON.stringify({ csrfToken: "csrf-abc" }));
      return;
    }

    if (req.url === "/api/auth/session" && req.method === "GET") {
      sessionCount += 1;
      if (req.headers.cookie !== "noexp_session=sess-123") {
        res.writeHead(401, { "Content-Type": "application/json" });
        res.end(JSON.stringify({ error: "missing session cookie" }));
        return;
      }
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ csrfToken: "csrf-refreshed" }));
      return;
    }

    if (req.url === "/api/command" && req.method === "POST") {
      const csrf = req.headers["x-noexp-csrf"];
      if (
        req.headers.cookie !== "noexp_session=sess-123" ||
        (csrf !== "csrf-abc" && csrf !== "csrf-refreshed")
      ) {
        res.writeHead(401, { "Content-Type": "application/json" });
        res.end(JSON.stringify({ error: "unauthorized" }));
        return;
      }
      const cmd = JSON.parse(bodyText);
      receivedCommands.push(cmd);
      if (cmd.cmd === "create_conversation") {
        res.writeHead(200, { "Content-Type": "application/json" });
        res.end(
          JSON.stringify({
            id: "conv-1",
            title: cmd.args.title ?? "New Chat",
            activeModel: cmd.args.activeModel ?? "gpt-4.1",
            skillId: cmd.args.skillId ?? null,
            rootMessageId: null,
            rollingSummary: null,
            createdAt: "2026-01-01T00:00:00Z",
            updatedAt: "2026-01-01T00:00:00Z",
          }),
        );
        return;
      }
      res.writeHead(400, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ error: `unsupported cmd ${cmd.cmd}` }));
      return;
    }

    if (req.url === "/api/events" && req.method === "GET") {
      if (
        req.headers.cookie !== "noexp_session=sess-123" ||
        req.headers["x-noexp-csrf"] !== "csrf-abc"
      ) {
        res.writeHead(401, { "Content-Type": "application/json" });
        res.end(JSON.stringify({ error: "unauthorized events" }));
        return;
      }
      res.writeHead(200, {
        "Content-Type": "text/event-stream",
        "Cache-Control": "no-cache",
        Connection: "keep-alive",
      });
      sseRes = res;
      // Split a UTF-8 SSE frame across two chunks to verify incremental decoding
      const frame = `data: ${JSON.stringify({
        event: "run:delta",
        payload: {
          runId: "r1",
          conversationId: "conv-1",
          messageId: "m1",
          delta: "你好 noexp",
        },
      })}\n\n`;
      const buf = Buffer.from(frame, "utf8");
      res.write(buf.subarray(0, 35));
      setTimeout(() => {
        if (!res.destroyed) res.write(buf.subarray(35));
      }, 20);
      return;
    }

    res.writeHead(404);
    res.end();
  });

  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const baseUrl = `http://127.0.0.1:${port}`;

  // Cookie-aware fetch wrapper simulating browser same-origin cookie jar
  const fetchWithCookies = async (url, init = {}) => {
    const headers = new Headers(init.headers);
    if (cookieJar) headers.set("cookie", cookieJar);
    const resp = await fetch(url, { ...init, headers });
    const setCookie = resp.headers.get("set-cookie");
    if (setCookie) {
      cookieJar = setCookie.split(";")[0];
    }
    return resp;
  };

  try {
    // 1. Initial load with one-time bootstrap token in URL hash
    let replacedUrl = null;
    const client1 = httpShell.createHttpShellClient({
      baseUrl,
      fetchImpl: fetchWithCookies,
      getLocationHref: () => `${baseUrl}/#token=one-time-secret`,
      replaceLocationUrl: (nextUrl) => {
        replacedUrl = nextUrl;
      },
    });

    const created = await client1.sendCommand({
      cmd: "create_conversation",
      args: { title: "Hello", activeModel: "gpt-4.1", skillId: null },
    });
    assert.equal(created.id, "conv-1");
    assert.equal(created.activeModel, "gpt-4.1");
    assert.equal(exchangeCount, 1);
    assert.equal(replacedUrl, `${baseUrl}/`);
    assert.equal(receivedCommands[0].args.activeModel, "gpt-4.1");

    // 2. Event stream receives split UTF-8 RunEvent and unwraps payload
    const receivedDeltas = [];
    const unlisten = await client1.listen("run:delta", (payload) => {
      receivedDeltas.push(payload);
    });
    await new Promise((resolve) => setTimeout(resolve, 100));
    assert.equal(receivedDeltas.length, 1);
    assert.equal(receivedDeltas[0].delta, "你好 noexp");
    unlisten();
    if (sseRes && !sseRes.destroyed) sseRes.end();

    // 3. Simulated page refresh (no token in URL) recovers session via GET /api/auth/session
    const client2 = httpShell.createHttpShellClient({
      baseUrl,
      fetchImpl: fetchWithCookies,
      getLocationHref: () => `${baseUrl}/`,
      replaceLocationUrl: () => {},
    });
    const created2 = await client2.sendCommand({
      cmd: "create_conversation",
      args: { title: "After Reload", activeModel: "claude-sonnet-4", skillId: null },
    });
    assert.equal(created2.title, "After Reload");
    assert.equal(sessionCount, 1);
  } finally {
    if (sseRes && !sseRes.destroyed) sseRes.end();
    await new Promise((resolve) => server.close(resolve));
  }
});

test("[A-08] frontend removes duplicate model catalog and heuristic spec synthesis", async () => {
  const modelsMod = await buildAndImport("src/core/models.ts", "models.mjs");
  assert.equal(
    "CURATED_MODELS" in modelsMod,
    false,
    "src/core/models.ts must not export duplicate CURATED_MODELS catalog",
  );
  assert.equal(
    "synthesizeModelSpec" in modelsMod,
    false,
    "src/core/models.ts must not export heuristic synthesizeModelSpec",
  );
  assert.equal(
    "RawGatewayModelItem" in modelsMod,
    false,
    "src/core/models.ts must not export RawGatewayModelItem",
  );

  const custom = modelsMod.createCustomModelSpec("my-custom-id", "My Model", "claude");
  assert.equal(custom.id, "my-custom-id");
  assert.equal(custom.name, "My Model");
  assert.equal(custom.provider, "claude");
  assert.deepEqual(custom.tags, ["Custom"]);
});

test("LiveStudioPane builds noexp-preview-render postMessage payload for isolated sandbox host", async () => {
  const pane = await buildAndImport(
    "src/features/preview/LiveStudioPane.tsx",
    "LiveStudioPane.mjs",
  );
  assert.deepEqual(pane.createPreviewRenderMessage("<h1>Hi</h1>"), {
    type: "noexp-preview-render",
    html: "<h1>Hi</h1>",
  });
});

import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import { EventEmitter, once } from "node:events";
import { tmpdir } from "node:os";
import path from "node:path";
import { copyFile, mkdir, mkdtemp, rm } from "node:fs/promises";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { build } from "vite";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const rootDir = path.resolve(".");
const outDir = scratchDir("artifact-sandbox");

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
  return importBuiltFile(path.join(outDir, outName));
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

test("[A-01][A-08] HTTP shell issues a session without a code and reads the NOEXP catalog over it", async (t) => {
  const [httpShell, transport] = await Promise.all([
    buildAndImport("src/core/transport/httpShell.ts", "httpShell.mjs"),
    buildAndImport("src/core/transport/index.ts", "transport.mjs"),
  ]);
  assert.equal(transport.getPreviewSandboxUrl({ isTauri: false, platform: "MacIntel" }), "/__preview_sandbox");
  assert.equal(transport.getPreviewSandboxUrl({ isTauri: true, platform: "MacIntel" }), "noexp-preview://localhost/sandbox");
  assert.equal(transport.getPreviewSandboxUrl({ isTauri: true, platform: "Win32" }), "http://noexp-preview.localhost/sandbox");

  const dir = await mkdtemp(path.join(tmpdir(), "noexp-auth-catalog-"));
  let server;
  let unlisten;
  try {
    const distDir = path.join(dir, "dist");
    await mkdir(distDir);
    await copyFile(path.join(rootDir, "index.html"), path.join(distDir, "index.html"));
    server = await startServer({ binary: serverBinary().path, dataDir: path.join(dir, "data"), distDir });
    const { baseUrl } = server;
    const events = new EventEmitter();
    const requests = [];
    let cookie = "";
    // Node fetch has no browser cookie jar. The Rust process handles every HTTP response.
    async function fetchWithCookies(url, init = {}) {
      const headers = new Headers(init.headers);
      if (cookie) headers.set("cookie", cookie);
      const response = await fetch(url, { ...init, headers });
      const setCookie = response.headers.get("set-cookie");
      if (setCookie) cookie = setCookie.split(";", 1)[0];
      const pathname = new URL(url).pathname;
      requests.push({ pathname, status: response.status });
      if (pathname === "/api/events" && response.ok) events.emit("stream-open");
      return response;
    }

    const client = httpShell.createHttpShellClient({
      baseUrl,
      fetchImpl: fetchWithCookies,
      useGlobalBus: false,
    });
    const created = await client.sendCommand({
      cmd: "create_conversation", args: { title: "传输验收" },
    });
    assert.equal(created.title, "传输验收");
    // Without a model the conversation takes the saved default (kernel::DEFAULT_MODEL_ID here).
    const defaultModel = (await client.sendCommand({ cmd: "get_config" })).defaultModel;
    assert.equal(created.activeModel, defaultModel);
    const sessions = requests.filter(({ pathname }) => pathname === "/api/auth/session");
    assert.ok(sessions.length >= 1 && sessions.every(({ status }) => status === 200),
      `sessions are issued automatically without a code: ${JSON.stringify(sessions)}`);
    assert.ok(!requests.some(({ pathname }) => pathname === "/api/auth/exchange"), "no token exchange");
    const denied = await fetchWithCookies(`${baseUrl}/api/command`, {
      method: "POST", headers: { "content-type": "application/json" },
      body: JSON.stringify({ cmd: "list_conversations", args: {} }),
    });
    assert.equal(denied.status, 403);
    await denied.arrayBuffer();

    const palace = await client.sendCommand({ cmd: "save_palace", args: { palace: {
      id: "transport", name: "Transport", backend: "embedded_sqlite",
      chunkSize: 500, chunkOverlap: 50,
    } } });
    const opened = once(events, "stream-open", { signal: AbortSignal.timeout(10000) });
    unlisten = await client.listen("memory:remembered", (payload) => events.emit("entry", payload));
    await opened;
    const received = once(events, "entry", { signal: AbortSignal.timeout(10000) });
    const entry = await client.sendCommand({ cmd: "remember_entry", args: {
      palaceId: palace.id, room: "notes", content: "中文 SSE 往返", conversationId: created.id,
    } });
    const [payload] = await received;
    assert.equal(payload.conversationId, created.id);
    assert.equal(payload.entry.id, entry.id);
    assert.equal(payload.entry.content, "中文 SSE 往返");

    const sessionsBefore = requests.filter(({ pathname }) => pathname === "/api/auth/session").length;
    const cookieBefore = cookie;
    const restored = httpShell.createHttpShellClient({
      baseUrl, fetchImpl: fetchWithCookies, useGlobalBus: false,
    });
    const conversations = await restored.sendCommand({ cmd: "list_conversations", args: {} });
    assert.ok(conversations.some(({ id }) => id === created.id));
    assert.deepEqual(requests.filter(({ pathname }) => pathname === "/api/auth/session").slice(sessionsBefore),
      [{ pathname: "/api/auth/session", status: 200 }]);
    assert.equal(cookie, cookieBefore, "a reopened client reuses the existing session cookie");

    await t.test("[A-08] an unverified catalog is empty and unsupported model selection cannot change the saved conversation", async () => {
      const config = await restored.sendCommand({ cmd: "get_config" });
      assert.equal(config.gatewayBaseUrl, "https://ai.noexp.net/v1", "the official server build reports the official gateway");
      assert.equal(config.gatewayGray, false);
      assert.equal(config.hasApiKey, false);
      assert.deepEqual(await restored.sendCommand({ cmd: "list_models" }), []);
      await assert.rejects(restored.sendCommand({ cmd: "update_conversation_model", args: {
        conversationId: created.id, model: "unlisted-model",
      } }), /MDL-001/);
      const saved = await restored.sendCommand({ cmd: "list_conversations", args: {} });
      assert.equal(saved.find(({ id }) => id === created.id).activeModel, defaultModel);
    });
  } finally {
    unlisten?.();
    if (server) await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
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

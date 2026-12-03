import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";

async function waitFor(condition, description, timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const value = await condition();
    if (value) return value;
    assert.ok(Date.now() < deadline, description);
    await delay(20);
  }
}

/** A real server plus the real HTTP transport bundle, in a temp folder released after the test. */
async function realServer(t, label, serverOpts = {}) {
  const dir = await mkdtemp(path.join(tmpdir(), `noexp-${label}-`));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const distDir = path.join(dir, "dist");
  await mkdir(distDir);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Local HTTP shell</title>");
  const server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), ...serverOpts });
  deferCleanup(t, () => server.stop());
  const { createHttpShellClient } = await bundleAndImport(dir, "src/core/transport/httpShell.ts", "http-shell.mjs");
  return { dir, server, createHttpShellClient };
}

/** One browser cookie jar shared by every tab (client) that fetches through it. */
function cookieJar(baseUrl) {
  let cookie = "";
  return {
    clear() { cookie = ""; },
    async fetch(input, init = {}) {
      const target = new URL(input);
      const headers = new Headers(init.headers);
      headers.set("origin", new URL(baseUrl).origin);
      if (cookie) headers.set("cookie", cookie);
      const response = await fetch(target, { ...init, headers });
      const next = response.headers.get("set-cookie");
      if (next) cookie = next.split(";", 1)[0];
      return response;
    },
  };
}

test("[FE-01] a tab whose CSRF token went stale after another tab was issued a new session recovers on its next command", async (t) => {
  const { server, createHttpShellClient } = await realServer(t, "csrf-tabs");
  const jar = cookieJar(server.baseUrl);
  const tab = (name) => createHttpShellClient({ baseUrl: server.baseUrl, useGlobalBus: false, fetchImpl: (i, init) => jar.fetch(i, init), pageBuild: name });
  const tabA = tab(null);
  const tabB = tab(null);
  await tabA.sendCommand({ cmd: "get_config" });
  await tabB.sendCommand({ cmd: "get_config" });

  // Tab A is issued a new session (its cookie was gone, as after expiry or a server restart);
  // the shared jar now holds the new cookie while tab B still caches the old CSRF token.
  jar.clear();
  await tabA.ensureSession(true);
  await tabA.sendCommand({ cmd: "get_config" });

  const config = await tabB.sendCommand({ cmd: "get_config" });
  assert.equal(typeof config, "object", "tab B's command succeeds against the shared new session");

  // The same again, but tab B's first request after the switch is an event replay.
  jar.clear();
  await tabA.ensureSession(true);
  const replay = await tabB.replayEvents({ sinceId: 0 });
  assert.equal(typeof replay.headStreamId, "number", "tab B's event replay succeeds against the new session");
});

/** Splits an SSE byte stream into whole frames and passes each through `keep` before the page sees it. */
function filterSse(body, keep) {
  const decoder = new TextDecoder();
  const encoder = new TextEncoder();
  let buffer = "";
  return body.pipeThrough(new TransformStream({
    transform(chunk, controller) {
      buffer += decoder.decode(chunk, { stream: true });
      let end;
      while ((end = buffer.indexOf("\n\n")) !== -1) {
        const frame = buffer.slice(0, end + 2);
        buffer = buffer.slice(end + 2);
        const data = frame.split("\n").filter((l) => l.startsWith("data:")).map((l) => l.slice(5).trimStart()).join("\n");
        let parsed = null;
        try { parsed = data ? JSON.parse(data) : null; } catch { parsed = null; }
        if (keep(parsed)) controller.enqueue(encoder.encode(frame));
      }
    },
  }));
}

/** Points the real server at the local Responses gateway, as the account settings would. */
async function useLocalGateway(client) {
  const config = await client.sendCommand({ cmd: "get_config" });
  await client.sendCommand({ cmd: "save_config", args: { config: { ...config, gatewayTransport: "http", apiKey: "loopback-only-test-token", hasApiKey: true } } });
}

function sendMessage(client, conversationId, content) {
  return client.sendCommand({ cmd: "send_message", args: { req: {
    conversationId, parentId: null, content, model: null, skillId: null,
    attachments: [], enableThinking: false, enableBrowser: false,
  } } });
}

test("[FE-02] run events that arrive while a gap replay is pending still reach the page, including run:done", async (t) => {
  const gateway = await createGateway();
  deferCleanup(t, () => gateway.close());
  const { server, createHttpShellClient } = await realServer(t, "replay-tail", { gatewayPort: gateway.port });
  const jar = cookieJar(server.baseUrl);

  let runId = null;
  let deltasSeen = 0;
  let doneForwarded = false;
  let replayAnswered = false;
  let releaseReplay;
  const replayHeld = new Promise((resolve) => { releaseReplay = resolve; });
  const client = createHttpShellClient({
    baseUrl: server.baseUrl,
    useGlobalBus: false,
    async fetchImpl(input, init) {
      const url = new URL(input);
      const response = await jar.fetch(input, init);
      if (url.pathname === "/api/events" && response.ok) {
        // The network loses this run's second delta frame; everything else passes in order.
        const body = filterSse(response.body, (frame) => {
          if (runId === null || frame?.payload?.runId !== runId) return true;
          if (frame.event === "run:done") doneForwarded = true;
          if (frame.event !== "run:delta") return true;
          deltasSeen += 1;
          return deltasSeen !== 2;
        });
        return new Response(body, { status: response.status, headers: response.headers });
      }
      if (url.pathname === "/api/events/replay" && url.searchParams.get("run_id")) {
        // The server answers now; the answer reaches the page only after the run has finished.
        const text = await response.text();
        replayAnswered = true;
        await replayHeld;
        return new Response(text, { status: response.status, headers: response.headers });
      }
      return response;
    },
  });

  await useLocalGateway(client);
  const chat = await client.sendCommand({ cmd: "create_conversation", args: { title: "Replay tail", activeModel: BENCH_MODEL } });
  let resumeGateway;
  const gatewayPaused = new Promise((resolve) => { resumeGateway = resolve; });
  gateway.on("fe02", { chunks: ["one ", "two ", "three ", "four ", "five"], chunkDelayMs: 60, pauseBeforeChunk: { index: 3, resume: gatewayPaused } });

  const done = [];
  const deltas = [];
  const stops = await Promise.all([
    client.listen("run:done", (ev) => done.push(ev.runId)),
    client.listen("run:delta", (ev) => deltas.push(ev.delta)),
  ]);
  deferCleanup(t, () => stops.forEach((stop) => stop()));
  await delay(200);
  runId = (await sendMessage(client, chat.id, "[[fe02]] go")).runId;

  await waitFor(() => replayAnswered, "The dropped delta opens a gap and the page asks for a replay");
  resumeGateway();
  await waitFor(() => doneForwarded, "The run finishes on the server and run:done travels over the stream");
  await delay(100);
  releaseReplay();

  await waitFor(() => done.length > 0, "run:done reaches the page after the replay answer arrives");
  assert.deepEqual(done, [runId]);
  assert.equal(deltas.join(""), "one two three four five", "every delta is delivered once, in order");
});

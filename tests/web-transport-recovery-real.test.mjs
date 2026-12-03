import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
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

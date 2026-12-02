import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { mkdir, mkdtemp, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";

async function waitFor(condition, description) {
  const deadline = Date.now() + 10000;
  for (;;) {
    const value = await condition();
    if (value) return value;
    assert.ok(Date.now() < deadline, typeof description === "function" ? description() : description);
    await delay(20);
  }
}

async function readJsonLogLines(dir) {
  const entries = await readdir(dir, { recursive: true, withFileTypes: true });
  const records = [];
  for (const entry of entries) {
    if (!entry.isFile() || !entry.name.endsWith(".log")) continue;
    const text = await readFile(path.join(entry.parentPath, entry.name), "utf8");
    for (const line of text.split("\n")) {
      if (!line.startsWith("{")) continue;
      records.push(JSON.parse(line));
    }
  }
  return records;
}

test("[GOV-020] logWarn/logError print to the console and land in the real backend log", async () => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-client-log-"));
  const distDir = path.join(dir, "dist");
  const dataDir = path.join(dir, "data");
  const bundleDir = path.resolve(".test-cache", `client-log-${randomUUID()}`);
  const original = { fetch: globalThis.fetch, warn: console.warn, error: console.error };
  const hadWindow = "window" in globalThis;
  let server;
  try {
    await mkdir(distDir);
    await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Local HTTP shell</title>");
    server = await startServer({ binary: serverBinary().path, distDir, dataDir });

    // The production transport talks to its page origin and unlocks with the URL token.
    // Node has neither a page nor a cookie jar: resolve relative URLs against the real
    // server and carry its session cookie, forwarding real requests unchanged otherwise.
    let cookie = "";
    globalThis.window = {
      location: { href: `${server.baseUrl}/?token=${server.bootstrapToken}` },
      history: { replaceState() {} },
    };
    globalThis.fetch = async (input, init = {}) => {
      const target = new URL(String(input), server.baseUrl);
      const headers = new Headers(init.headers);
      headers.set("origin", target.origin);
      if (cookie) headers.set("cookie", cookie);
      const response = await original.fetch(target, { ...init, headers });
      const next = response.headers.get("set-cookie");
      if (next) cookie = next.split(";", 1)[0];
      return response;
    };
    const printed = [];
    console.warn = (...args) => printed.push({ level: "warn", args });
    console.error = (...args) => printed.push({ level: "error", args });

    // Bundle inside the repository so the bundle's external packages resolve from node_modules.
    const { logWarn, logError } = await bundleAndImport(bundleDir, "src/core/log/index.ts", "client-log.mjs");
    const warnProbe = `warn-probe-${randomUUID()}`;
    const errorProbe = `error-probe-${randomUUID()}`;
    logWarn("client-log-test", "probe_warn", new Error(warnProbe));
    logError("client-log-test", "probe_error", errorProbe, "run-probe-1");

    assert.equal(printed[0].level, "warn");
    assert.equal(printed[0].args[0], "[noexp/client-log-test] probe_warn:");
    assert.equal(printed[0].args[1].message, warnProbe);
    assert.deepEqual(printed[1], {
      level: "error",
      args: ["[noexp/client-log-test] probe_error:", errorProbe],
    });

    const [warnRecord, errorRecord] = await waitFor(async () => {
      const records = await readJsonLogLines(dataDir);
      const find = (probe) => records.find((r) => r.fields?.message === probe);
      const pair = [find(warnProbe), find(errorProbe)];
      return pair.every(Boolean) ? pair : null;
    }, () => `both entries must be written to the server log; printed=${JSON.stringify(printed.map((p) => [p.args[0], String(p.args[1])]))}`);
    assert.equal(warnRecord.level, "WARN");
    assert.equal(warnRecord.fields.module, "client-log-test");
    assert.equal(warnRecord.fields.event, "probe_warn");
    assert.equal(errorRecord.level, "ERROR");
    assert.equal(errorRecord.fields.event, "probe_error");
    assert.equal(errorRecord.fields.run_id, "run-probe-1");
    assert.equal(printed.length, 2, "a successful forward prints nothing else");

    // With the backend gone the forward fails; that failure is printed once and is
    // not itself forwarded (which would fail again, forever).
    await server.stop();
    const offlineProbe = `offline-probe-${randomUUID()}`;
    logWarn("client-log-test", "probe_offline", offlineProbe);
    await waitFor(
      () => printed.some((p) => p.args[0] === "[noexp/log] failed to forward client log:"),
      "the failed forward must be reported on the console",
    );
    await delay(500);
    assert.deepEqual(
      printed.slice(2).map((p) => p.args[0]),
      ["[noexp/client-log-test] probe_offline:", "[noexp/log] failed to forward client log:"],
    );
  } finally {
    globalThis.fetch = original.fetch;
    console.warn = original.warn;
    console.error = original.error;
    if (!hadWindow) delete globalThis.window;
    if (server?.isRunning()) await server.stop();
    await rm(dir, { recursive: true, force: true });
    await rm(bundleDir, { recursive: true, force: true });
  }
});

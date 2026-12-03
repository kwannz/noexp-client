/**
 * 职责：对共享 Chromium 池进行故障注入与隔离性验证，证明单页崩溃或浏览器主进程崩溃不会污染兄弟用例，且退出后零孤儿进程。
 * 边界与依赖：位于 tests/ 测试套件，直接驱动真实 scripts/lib/chromium-pool.mjs 与真实 Chromium 进程，不修改产品代码。
 * 核心不变量：同池两个租约 localStorage 严格隔离；Page.crash/Target.closeTarget 不影响兄弟上下文；Browser.crash 后自动重启恢复且 stop() 后零残留进程。
 */
import assert from "node:assert/strict";
import http from "node:http";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { startChromiumPool } from "../scripts/lib/chromium-pool.mjs";
import { descendantProcesses, processStates } from "../bench/lib/processes.mjs";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";

async function withPoolEnv(pool, fn) {
  const prev = {
    broker: process.env.NOEXP_TEST_CHROMIUM_BROKER,
    token: process.env.NOEXP_TEST_CHROMIUM_TOKEN,
    bin: process.env.NOEXP_TEST_CHROMIUM_POOL_BIN,
  };
  process.env.NOEXP_TEST_CHROMIUM_BROKER = pool.brokerUrl;
  process.env.NOEXP_TEST_CHROMIUM_TOKEN = pool.token;
  process.env.NOEXP_TEST_CHROMIUM_POOL_BIN = pool.binary;
  try {
    return await fn();
  } finally {
    if (prev.broker === undefined) delete process.env.NOEXP_TEST_CHROMIUM_BROKER;
    else process.env.NOEXP_TEST_CHROMIUM_BROKER = prev.broker;
    if (prev.token === undefined) delete process.env.NOEXP_TEST_CHROMIUM_TOKEN;
    else process.env.NOEXP_TEST_CHROMIUM_TOKEN = prev.token;
    if (prev.bin === undefined) delete process.env.NOEXP_TEST_CHROMIUM_POOL_BIN;
    else process.env.NOEXP_TEST_CHROMIUM_POOL_BIN = prev.bin;
  }
}

test("[PHASE1-POOL-01] pooled BrowserContexts stay isolated, survive target crash and browser crash, and leave zero orphan Chromium processes", { timeout: 60_000 }, async (t) => {
  const binary = chromiumExecutable();
  if (!binary) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");

  const server = http.createServer((_req, res) => {
    res.writeHead(200, { "content-type": "text/html" });
    res.end("<!doctype html><title>Pool Fault Test</title><body>ok</body>");
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const pageUrl = `http://127.0.0.1:${server.address().port}/`;

  let pool = null;
  let leaseA = null;
  let leaseB = null;
  let leaseC = null;
  let bodyError;
  const observedPids = new Set();

  try {
    pool = await startChromiumPool(binary, { eager: true });
    const initialPid = pool.pid;
    assert.ok(initialPid, "pool must launch a real Chromium browser");
    observedPids.add(initialPid);
    for (const p of descendantProcesses(initialPid)) {
      if (/(?:^|\s)--type=/.test(p.command)) observedPids.add(p.pid);
    }

    await withPoolEnv(pool, async () => {
      // 1. Two concurrent leases get distinct isolated BrowserContexts.
      leaseA = await startTestChromium(binary, "/unused-profile-a");
      leaseB = await startTestChromium(binary, "/unused-profile-b");
      assert.ok(leaseA.browserContextId && leaseB.browserContextId, "leases must carry BrowserContext IDs");
      assert.notEqual(leaseA.browserContextId, leaseB.browserContextId, "each test must get its own BrowserContext");

      const pageA = await leaseA.open(pageUrl);
      const pageB = await leaseB.open(pageUrl);
      await pageA.evaluate('localStorage.setItem("pool-iso", "from-A")');
      assert.equal(await pageA.evaluate('localStorage.getItem("pool-iso")'), "from-A");
      assert.equal(await pageB.evaluate('localStorage.getItem("pool-iso")'), null,
        "BrowserContext B must not see localStorage written in BrowserContext A");

      // 2. Fault injection #1: crash pageA's renderer target via CDP Page.crash; sibling pageB must remain unaffected.
      await assert.rejects(pageA.call("Page.crash"), /crashed|closed/i);
      assert.equal(await pageB.evaluate("21 * 2"), 42,
        "crashing one test's page target must not poison a sibling test's BrowserContext");
      await leaseA.stop();
      leaseA = null;
      assert.equal(await pageB.evaluate("document.title"), "Pool Fault Test",
        "releasing the crashed lease must leave sibling contexts intact");

      // 3. Fault injection #2: crash the entire Chromium browser process; pool must auto-restart for the next test.
      const beforeEpoch = pool.epoch;
      await assert.rejects(pageB.call("Browser.crash"), /connection closed/i);
      await leaseB.stop();
      leaseB = null;

      // Give the OS a moment to report process exit before next acquire.
      await delay(50);
      leaseC = await startTestChromium(binary, "/unused-profile-c");
      assert.ok(pool.epoch > beforeEpoch, "pool must advance epoch after automatic restart");
      assert.ok(pool.restarts >= 1, "pool must record the automatic restart");
      assert.ok(pool.pid && pool.pid !== initialPid, "restarted Chromium must have a fresh PID");
      observedPids.add(pool.pid);
      for (const p of descendantProcesses(pool.pid)) {
        if (/(?:^|\s)--type=/.test(p.command)) observedPids.add(p.pid);
      }

      const pageC = await leaseC.open(pageUrl);
      assert.equal(await pageC.evaluate("40 + 2"), 42, "fresh lease after crash recovery must execute normally");
      assert.equal(await pageC.evaluate('localStorage.getItem("pool-iso")'), null);
      await leaseC.stop();
      leaseC = null;
    });

    // 4. Stop pool and verify ZERO orphan Chromium processes survive.
    await pool.stop();
    pool = null;

    if (process.platform !== "win32") {
      const survivors = processStates([...observedPids]).filter((p) => !p.state.startsWith("Z"));
      assert.deepEqual(survivors, [], `expected zero orphan Chromium processes after pool stop, found: ${JSON.stringify(survivors)}`);
    }
  } catch (err) {
    bodyError = err;
  } finally {
    await cleanupResources([
      () => leaseA?.stop(),
      () => leaseB?.stop(),
      () => leaseC?.stop(),
      () => pool?.stop(),
      () => new Promise((resolve) => { server.closeAllConnections(); server.close(resolve); }),
    ], bodyError);
  }
});

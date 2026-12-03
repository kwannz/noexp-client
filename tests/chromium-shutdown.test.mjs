import assert from "node:assert/strict";
import http from "node:http";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { descendantProcesses, processStates } from "../bench/lib/processes.mjs";

test("[NC-CL-10-BROWSER-03] an exited Chromium is not force-killed while Node delays its exit notification", { timeout: 30_000 }, async (t) => {
  if (process.platform === "win32") return t.skip("Requires POSIX process states and a zombie observation");
  const binary = chromiumExecutable();
  if (!binary) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-chromium-delayed-exit-"));
  let browser, bodyError;
  try {
    browser = await startTestChromium(binary, dir, [], { isolated: true });
    const page = await browser.open("about:blank");
    const main = descendantProcesses(process.pid).find((p) => p.ppid === process.pid && p.command.includes(`--user-data-dir=${dir}`));
    assert.ok(main, "observe the actual isolated Chromium child");
    let observedExit = false;
    const pending = page.evaluate("new Promise(() => {})").catch((error) => {
      assert.equal(error.code, "CDP_CONNECTION_CLOSED");
      // The real browser has received Browser.close. Only Node is busy; Chrome can finish.
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 5200);
      const state = processStates([main.pid])[0];
      assert.ok(!state || state.state.startsWith("Z"), "Chrome has exited before Node dispatches its exit notification");
      observedExit = true;
      return error;
    });
    const [result] = await Promise.all([browser.stop(), pending]);
    assert.equal(observedExit, true);
    assert.deepEqual(result, { code: 0, signal: null });
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});

for (const pause of ["after", "before"]) {
  test(`[NC-CL-10-BROWSER-03] the five-second watchdog stops the whole live tree paused ${pause} the shutdown request`, { timeout: 30_000 }, async (t) => {
    if (process.platform === "win32") return t.skip("Requires POSIX SIGSTOP and process states");
    const binary = chromiumExecutable();
    if (!binary) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
    const dir = await mkdtemp(path.join(tmpdir(), "noexp-chromium-live-timeout-"));
    let browser, bodyError;
    let identities = [];
    try {
      browser = await startTestChromium(binary, dir, [], { isolated: true });
      const page = await browser.open("about:blank");
      const children = descendantProcesses(process.pid);
      const main = children.find((p) => p.ppid === process.pid && p.command.includes(`--user-data-dir=${dir}`));
      const utility = main && descendantProcesses(main.pid).find((p) => p.command.includes("--type=utility"));
      assert.ok(main && utility, "observe this Chromium's real main and utility processes");
      identities = processStates([main.pid, utility.pid]);
      let suspended = false;
      const suspend = () => {
        process.kill(utility.pid, "SIGSTOP");
        process.kill(main.pid, "SIGSTOP");
        suspended = true;
      };
      // Before: CDP cannot answer at all. After: the shutdown command has replied. In either case
      // both actual processes must be stopped; killing only the main process would leave an orphan.
      const pending = pause === "after" ? page.evaluate("new Promise(() => {})").catch((error) => {
        assert.equal(error.code, "CDP_CONNECTION_CLOSED");
        suspend();
        return error;
      }) : Promise.resolve();
      if (pause === "before") suspend();
      const started = performance.now();
      const [failure] = await Promise.all([browser.stop().then(() => null, (error) => error), pending]);
      assert.equal(suspended, true);
      assert.match(failure?.message ?? "", /Chromium required a forced shutdown/);
      assert.ok(failure.actual >= 2, "both live main and utility must be force-stopped, not ignored");
      assert.match(failure.message, /"state":"T/);
      assert.match(failure.message, /"signal":"SIGKILL"/);
      const elapsed = performance.now() - started;
      assert.ok(elapsed >= 4900 && elapsed < 6000, `the unchanged five-second watchdog must act; elapsed ${elapsed.toFixed(1)} ms`);
      browser = null; // the real forced stop has completed and its failure was asserted above.
    } catch (error) {
      bodyError = error;
    } finally {
      await cleanupResources([
        () => {
          for (const p of processStates(identities.map((p) => p.pid))) {
            if (identities.some((before) => before.pid === p.pid && before.startedAt === p.startedAt) && !p.state.startsWith("Z")) {
              try { process.kill(p.pid, "SIGCONT"); } catch (error) { if (error.code !== "ESRCH") throw error; }
            }
          }
        },
        () => browser?.stop(),
        () => rm(dir, { recursive: true, force: true }),
      ], bodyError);
    }
  });
}

test("[NC-CL-10] a real browser shutdown rejects unfinished CDP calls when their socket closes", { timeout: 30_000 }, async (t) => {
  const binary = chromiumExecutable();
  if (!binary) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-chromium-pending-"));
  let browser;
  let bodyError;
  try {
    browser = await startTestChromium(binary, dir, [], { isolated: true });
    const page = await browser.open("about:blank");
    const waiting = page.evaluate("new Promise(() => {})").catch(error => error);
    await browser.stop();
    assert.match((await waiting).message, /connection closed/, "the pending call must fail when Chrome closes, not after its command timeout");
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});

test("[NC-CL-10] isolated Chromium shutdown is shared and finishes before its cache directory is removed", { timeout: 30_000 }, async (t) => {
  const binary = chromiumExecutable();
  if (!binary) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const root = await mkdtemp(path.join(tmpdir(), "noexp-chromium-shutdown-"));
  const server = http.createServer((req, res) => {
    if (req.url === "/") { res.end("<!doctype html><title>Shutdown test</title>"); return; }
    res.writeHead(200, { "content-type": "application/octet-stream", "cache-control": "max-age=3600" });
    res.end(Buffer.alloc(256 * 1024, "x"));
  });
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  let closing, survivor, bodyError;
  try {
    closing = await startTestChromium(binary, path.join(root, "closing"), [], { isolated: true });
    survivor = await startTestChromium(binary, path.join(root, "survivor"), [], { isolated: true });
    const page = await closing.open(`http://127.0.0.1:${server.address().port}/`);
    const other = await survivor.open("about:blank");
    assert.equal(await page.evaluate(`Promise.all(Array.from({ length: 24 }, (_, i) => fetch('/cache-' + i).then(r => r.arrayBuffer()))).then(values => values.reduce((total, value) => total + value.byteLength, 0))`), 24 * 256 * 1024);
    const first = closing.stop();
    const second = closing.stop();
    await Promise.all([first, second]);
    assert.equal(first, second, "concurrent cleanup callers must join the same shutdown");
    await rm(path.join(root, "closing"), { recursive: true });
    assert.equal(await other.evaluate("2 + 3"), 5, "shutting down one isolated profile must not stop another browser");
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => closing?.stop(),
      () => survivor?.stop(),
      () => new Promise(resolve => { server.closeAllConnections(); server.close(resolve); }),
      () => rm(root, { recursive: true, force: true }),
    ], bodyError);
  }
});

test("[NC-CL-10] an actual browser crash remains a shutdown failure", { timeout: 30_000 }, async (t) => {
  const binary = chromiumExecutable();
  if (!binary) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-chromium-crash-"));
  let browser, bodyError;
  try {
    browser = await startTestChromium(binary, dir, [], { isolated: true });
    const page = await browser.open("about:blank");
    await assert.rejects(page.call("Browser.crash"), /connection closed/);
    await assert.rejects(browser.stop(), /Chromium exited abnormally/);
    browser = null; // stop has already completed resource cleanup and reported the real crash.
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});

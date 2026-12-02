import assert from "node:assert/strict";
import http from "node:http";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";

test("[NC-CL-10] a real browser shutdown rejects unfinished CDP calls when their socket closes", { timeout: 30_000 }, async (t) => {
  const binary = chromiumExecutable();
  if (!binary) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-chromium-pending-"));
  let browser;
  let bodyError;
  try {
    browser = await startTestChromium(binary, dir);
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
    closing = await startTestChromium(binary, path.join(root, "closing"));
    survivor = await startTestChromium(binary, path.join(root, "survivor"));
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
    browser = await startTestChromium(binary, dir);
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

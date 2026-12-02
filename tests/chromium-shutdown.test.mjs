import assert from "node:assert/strict";
import http from "node:http";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";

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
  let closing, survivor;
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
  } finally {
    const stopped = await Promise.allSettled([closing?.stop(), survivor?.stop()]);
    await new Promise(resolve => { server.closeAllConnections(); server.close(resolve); });
    const removed = await Promise.allSettled([rm(root, { recursive: true, force: true })]);
    const errors = [...stopped, ...removed].filter(result => result.status === "rejected").map(result => result.reason);
    if (errors.length) throw new AggregateError(errors, "The isolated browser test could not clean up");
  }
});

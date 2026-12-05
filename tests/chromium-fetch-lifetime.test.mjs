// 职责：用真实 Chromium 验证 Fetch 拦截回调与停用之间的所有权和错误传播。
// 边界与依赖：隔离浏览器与本机 HTTP，复用正式测试 helper，不替换 CDP 或网络实现。
// 核心不变量：停用前回调完成，未接管请求由浏览器释放，协议错误仍使测试失败。
import assert from "node:assert/strict";
import http from "node:http";
import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { chromiumExecutable, interceptFetch, startTestChromium, until } from "./helpers/chromium.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

async function actualPage(t) {
  const binary = chromiumExecutable();
  assert.ok(binary, "An isolated Chromium is required");
  const dir = await mkdtemp(path.join(os.tmpdir(), "noexp-fetch-lifetime-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const requests = [];
  const server = http.createServer((req, res) => {
    requests.push(req.url);
    res.end(req.url === "/" ? "<!doctype html><title>Fetch lifecycle</title>" : "actual response");
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  deferCleanup(t, () => new Promise((resolve) => { server.closeAllConnections(); server.close(resolve); }));
  const browser = await startTestChromium(binary, dir, [], { isolated: true });
  deferCleanup(t, () => browser.stop());
  const page = await browser.open(`http://127.0.0.1:${server.address().port}/`);
  await until(() => page.evaluate('document.title === "Fetch lifecycle"'), "the real HTTP document loads");
  return { page, requests };
}

const patterns = [{ urlPattern: "*/probe/*", requestStage: "Request" }];

test("[TEST-CDP-FETCH-LIFETIME-01] stop cannot dispatch queued Fetch callbacks after disabling their domain", { timeout: 30_000 }, async (t) => {
  const { page, requests } = await actualPage(t);
  const interception = await interceptFetch(page, patterns, ({ requestId }) => page.call("Fetch.continueRequest", { requestId }));
  deferCleanup(t, () => interception.stop());
  await page.evaluate("window.fetchDone = Promise.all(Array.from({length:8}, (_, i) => fetch('/probe/' + i).then(r => r.text()))); 'started'");
  const first = interception.stop();
  assert.equal(first, interception.stop(), "concurrent stop callers share actual cleanup");
  await first;
  assert.deepEqual(await page.evaluate("window.fetchDone"), Array(8).fill("actual response"));
  assert.equal(requests.filter((url) => url.startsWith("/probe/")).length, 8);
});

test("[TEST-CDP-FETCH-LIFETIME-01] stop waits for an owned asynchronous continuation before disabling Fetch", { timeout: 30_000 }, async (t) => {
  const { page } = await actualPage(t);
  const captured = Promise.withResolvers();
  const release = Promise.withResolvers();
  let continued = false;
  const interception = await interceptFetch(page, patterns, async ({ requestId }) => {
    captured.resolve();
    await release.promise;
    await page.call("Fetch.continueRequest", { requestId });
    continued = true;
  });
  deferCleanup(t, () => { release.resolve(); return interception.stop(); });
  await page.evaluate("window.fetchDone = fetch('/probe/owned').then(r => r.text()); 'started'");
  await captured.promise;
  const stopping = interception.stop();
  await page.evaluate("1 + 1");
  assert.equal(continued, false, "the actual continuation is still held");
  release.resolve();
  await stopping;
  assert.equal(continued, true);
  assert.equal(await page.evaluate("window.fetchDone"), "actual response");
});

test("[TEST-CDP-FETCH-LIFETIME-01] a real invalid CDP continuation stays observable while stop releases the HTTP request", { timeout: 30_000 }, async (t) => {
  const { page } = await actualPage(t);
  const rejected = Promise.withResolvers();
  let interception = await interceptFetch(page, patterns, async ({ requestId }) => {
    try {
      await page.call("Fetch.continueRequest", { requestId: `${requestId}-invalid` });
    } catch (error) {
      rejected.resolve(error);
      throw error;
    }
  });
  deferCleanup(t, () => interception?.stop());
  await page.evaluate("window.fetchDone = fetch('/probe/error').then(r => r.text()); 'started'");
  const protocolError = await rejected.promise;
  assert.match(protocolError.message, /Invalid InterceptionId/);
  await assert.rejects(interception.stop(), (error) => JSON.stringify(error, ["message", "errors"]).includes(protocolError.message));
  assert.throws(() => interception.check(), (error) => error.errors.includes(protocolError));
  interception = null;
  assert.equal(await page.evaluate("window.fetchDone"), "actual response");
});

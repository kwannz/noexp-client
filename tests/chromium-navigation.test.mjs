// 职责：用真实延迟 HTTP 响应验证浏览器验收等待新文档后才继续操作。
// 边界与依赖：隔离 Chromium 与本机 HTTP，不替换 CDP 或页面加载。
// 核心不变量：重载确认后的旧 DOM 不能充当成功，新文档必须实际加载。
import assert from "node:assert/strict";
import http from "node:http";
import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { setImmediate } from "node:timers/promises";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { waitForDocument } from "./helpers/navigation.mjs";

test("[P9-UI-NAVIGATION] a reload acknowledgement cannot satisfy checks on the previous document", { timeout: 30000 }, async (t) => {
  const binary = chromiumExecutable();
  if (!binary) return t.skip("Requires Chromium");
  const dir = await mkdtemp(path.join(os.tmpdir(), "noexp-navigation-"));
  let browser, response, bodyError, reload, unsubscribeNavigation;
  let requests = 0;
  const requestReceived = Promise.withResolvers();
  const server = http.createServer((req, res) => {
    if (req.url !== "/") { res.writeHead(404).end(); return; }
    if (++requests === 1) res.end("<!doctype html><h1>first document</h1>");
    else { response = res; requestReceived.resolve(); }
  });
  try {
    await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
    browser = await startTestChromium(binary, dir);
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    const firstLoad = Promise.withResolvers();
    const unsubscribe = page.on("Page.loadEventFired", () => firstLoad.resolve());
    await page.call("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/` });
    await firstLoad.promise;
    unsubscribe();
    assert.equal(await page.evaluate("document.querySelector('h1').textContent"), "first document");
    const originalFrame = (await page.call("Page.getFrameTree")).frameTree.frame;
    let replaced = false;
    unsubscribeNavigation = page.on("Page.frameNavigated", ({ frame }) => {
      if (frame.id === originalFrame.id && frame.loaderId !== originalFrame.loaderId) replaced = true;
    });
    const acknowledged = Promise.withResolvers();
    let finished = false;
    reload = waitForDocument(page, async () => {
      const result = await page.call("Page.reload");
      acknowledged.resolve();
      return result;
    }).then(() => { finished = true; });
    await Promise.all([requestReceived.promise, acknowledged.promise]);
    await setImmediate();
    assert.equal(replaced, false, "the browser has not committed a replacement document");
    assert.equal(finished, false, "the real response is still withheld, so navigation cannot be complete");
    response.end("<!doctype html><h1>second document</h1>");
    await reload;
    assert.equal(replaced, true, "the browser committed the new document before continuing");
    assert.equal(await page.evaluate("document.querySelector('h1').textContent"), "second document");
  } catch (error) {
    bodyError = error;
  } finally {
    unsubscribeNavigation?.();
    if (response && !response.writableEnded) response.end("<!doctype html><h1>cleanup</h1>");
    await cleanupResources([
      () => reload,
      () => browser?.stop(),
      () => new Promise((resolve, reject) => server.close((error) => error ? reject(error) : resolve())),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});

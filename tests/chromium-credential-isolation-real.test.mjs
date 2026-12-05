// 职责：回归临时 HOME 下真实 Chromium 导航、Cookie 往返与正常退出。
// 边界与依赖：只启动环回 HTTP 服务和独立临时浏览器配置，不读取系统凭据。
// 核心不变量：浏览器必须完成两次真实导航及 Cookie 往返，超时或强杀均失败。
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import http from "node:http";
import { mkdtemp, mkdir, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { chromiumExecutable, startIsolatedTestChromium, until } from "./helpers/chromium.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

test("BENCH-100-CHROME-01 / BENCH-100-CHROME-PORT-01 isolated HOME persists a real Cookie without a keychain authorization stall", { timeout: 45000 }, async t => {
  const binary = chromiumExecutable();
  if (!binary) return t.skip("Chromium executable unavailable");
  const dir = await mkdtemp(path.join(os.tmpdir(), "noexp-chrome-credentials-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const previous = process.env.HOME;
  process.env.HOME = dir;
  deferCleanup(t, () => { if (previous === undefined) delete process.env.HOME; else process.env.HOME = previous; });
  const nonce = randomUUID(), cookies = [];
  const server = http.createServer((req, res) => {
    if (req.url === "/seed") res.setHeader("set-cookie", `bench=${nonce}; Max-Age=3600; Path=/; SameSite=Lax`);
    if (req.url === "/echo") cookies.push(req.headers.cookie ?? "");
    res.setHeader("content-type", "text/html");
    res.end(`<title>cookie roundtrip</title><main>${req.url === "/echo" ? req.headers.cookie ?? "missing" : "seeded"}</main>`);
  });
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  deferCleanup(t, () => new Promise((resolve, reject) => server.close(error => error ? reject(error) : resolve())));
  const url = `http://127.0.0.1:${server.address().port}`, profile = path.join(dir, "profile");
  await mkdir(profile);
  async function visit(browser, route, expected) {
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    await page.call("Page.navigate", { url: url + route });
    await until(() => page.evaluate(`document.querySelector('main')?.textContent === ${JSON.stringify(expected)}`), "real HTTP navigation must complete");
  }
  const first = await startIsolatedTestChromium(binary, profile);
  deferCleanup(t, () => first.stop());
  await visit(first, "/seed", "seeded");
  await visit(first, "/echo", `bench=${nonce}`);
  await first.stop();
  const second = await startIsolatedTestChromium(binary, profile);
  deferCleanup(t, () => second.stop());
  await visit(second, "/echo", `bench=${nonce}`);
  assert.deepEqual(cookies, [`bench=${nonce}`, `bench=${nonce}`]);
  await second.stop();
});

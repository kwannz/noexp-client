// 职责：验证浏览器就绪条只调用当前壳层提供的探针。
// 边界与依赖：真实生产页面、服务命令路由与 CDP 网络事件。
// 核心不变量：浏览器不得请求仅桌面可用的命令，也不得伪报桌面操控就绪。
import assert from "node:assert/strict";
import test from "node:test";
import { withApp, navigate, until } from "../bench/app-eval/fixture.mjs";

test("APP-QA-WEB-READINESS-01 web readiness avoids unsupported desktop commands", { timeout: 60000 }, async () => {
  await withApp("web-readiness", async (app) => {
    const commands = [];
    const off = app.page.on("Network.requestWillBeSent", ({ request }) => {
      if (request.url.endsWith("/api/command") && request.postData) commands.push(JSON.parse(request.postData).cmd);
    });
    try {
      await navigate(app);
      await until(() => app.page.evaluate("[...document.querySelectorAll('[data-capability-id]')].length === 4 && [...document.querySelectorAll('[data-capability-id]')].every(e => e.dataset.capabilityState !== 'checking')"), "actual readiness settled");
      assert.ok(commands.includes("run_diagnose"), "real shared diagnostics executed");
      assert.ok(!commands.includes("get_computer_status"), "desktop-only request must not be sent from Web");
      assert.equal(await app.page.evaluate("document.querySelector('[data-capability-id=computer]').dataset.capabilityState"), "missing");
    } finally { off(); }
  });
});

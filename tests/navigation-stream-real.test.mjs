// 职责：验证连续文档导航释放旧事件流，不耗尽浏览器同源连接。
// 边界与依赖：驱动生产前端、真实 HTTP 服务与独立 Chromium。
// 核心不变量：每次导航均能完成字体和命令请求，旧页面不得阻塞后续交互。
import assert from "node:assert/strict";
import test from "node:test";
import { withApp, navigate } from "../bench/app-eval/fixture.mjs";

test("APP-QA-NAV-STREAM-01 repeated navigation keeps font and command loading live", { timeout: 120000 }, async () => {
  await withApp("navigation-stream", async (app) => {
    for (let i = 0; i < 10; i++) {
      await navigate(app, "en", i % 2 ? "/integrations" : "/", { width: 390, height: 844 });
      assert.equal(await app.page.evaluate("document.fonts.status"), "loaded");
      const state = await app.page.evaluate("fetch('/api/auth/session').then(r => r.status)");
      assert.equal(state, 200);
    }
  });
});

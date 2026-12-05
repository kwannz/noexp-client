// 职责：验证技能完整页面在直接访问和重载时保持当前地址。
// 边界与依赖：真实生产页面与服务启动会话，不预置 React 状态。
// 核心不变量：会话初始化不得把 /skills 静默重定向到聊天首页。
import assert from "node:assert/strict";
import test from "node:test";
import { withApp, navigate } from "../bench/app-eval/fixture.mjs";

test("APP-QA-SKILLS-ROUTE-01 direct skills URL survives session initialization", { timeout: 90000 }, async () => {
  await withApp("skills-route", async (app) => {
    for (const width of [390, 1440]) {
      await navigate(app, "en", "/skills", { width, height: 900 });
      assert.equal(await app.page.evaluate("location.pathname"), "/skills");
      assert.ok(await app.page.evaluate("document.querySelector('[data-testid=entity-view]').innerText.includes('Skills')"));
    }
  });
});

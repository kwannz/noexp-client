// 职责：验证工作区和视口缩放不触发布局观察循环错误。
// 边界与依赖：实际浏览器布局、生产 Composer 与分栏工作区。
// 核心不变量：保留多行草稿；所有 window error 和未处理异常均使回归失败。
import assert from "node:assert/strict";
import test from "node:test";
import { withApp, navigate, composer, typeText, clickElement } from "../bench/app-eval/fixture.mjs";

test("APP-QA-RESIZE-01 composer resize completes without observer loop errors", { timeout: 60000 }, async () => {
  await withApp("resize-observer", async (app) => {
    await navigate(app);
    const draft = "A multiline draft that wraps as the workspace width changes. ".repeat(8);
    await typeText(app.page, composer, draft);
    await clickElement(app.page, 'header button[aria-label="Toggle right workspace"]');
    for (const width of [1200, 1440, 1000, 1440, 1100, 1440]) {
      await app.page.call("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 1, mobile: false });
      await app.page.evaluate("new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))");
      assert.equal(await app.page.evaluate(`document.querySelector(${JSON.stringify(composer)}).value`), draft);
    }
  });
});

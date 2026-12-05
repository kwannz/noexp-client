// 职责：验证三语设置页使用用户可理解的运行端名称。
// 边界与依赖：驱动真实生产页面与服务，不替换运行环境检测或翻译函数。
// 核心不变量：浏览器入口如实标明浏览器，界面不暴露框架与内部通信术语。
import assert from "node:assert/strict";
import test from "node:test";
import { withApp, navigate, clickElement, until } from "../bench/app-eval/fixture.mjs";

test("APP-QA-SETTINGS-COPY-01 settings name the actual browser without internal transport jargon", { timeout: 60000 }, () => withApp("settings-runtime-copy", async (app) => {
  for (const [locale, label] of [["en", "Browser"], ["zh-CN", "浏览器"], ["zh-TW", "瀏覽器"]]) {
    await navigate(app, locale);
    await clickElement(app.page, "[data-tool-entry=settings]");
    await until(() => app.page.evaluate("!!document.querySelector('[data-testid=settings-modal]')"), "real settings opened");
    const state = await app.page.evaluate(`(() => {
      const modal = document.querySelector('[data-testid=settings-modal]');
      return { text: modal.innerText, labels: [...modal.querySelectorAll('span')].map(e => e.textContent.trim()) };
    })()`);
    assert.doesNotMatch(state.text, /Local HTTP Shell|Tauri Native|Tauri 原生|Web 实时代理|Web 即時代理/);
    assert.equal(state.labels.filter(text => text === label).length, 1, `${locale}: actual browser label`);
  }
}));

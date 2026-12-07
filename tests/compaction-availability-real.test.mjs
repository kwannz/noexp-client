// 职责：验证未启用的自动压缩在真实设置中如实呈现且不可编辑。
// 边界与依赖：真实生产页面和 SQLite 配置，三种语言均走相同组件。
// 核心不变量：已保存偏好不能冒充运行状态；不可用控件不得更改配置或草稿。
import assert from "node:assert/strict";
import test from "node:test";
import { withApp, navigate, clickElement, until } from "../bench/app-eval/fixture.mjs";

test("APP-QA-COMPACTION-STATUS-01 automatic compaction preferences are honestly read-only", { timeout: 60000 }, () => withApp("compaction-availability", async (app) => {
  const before = await app.client.command("get_config");
  for (const [locale, notice] of [["en", "Automatic compaction is unavailable"], ["zh-CN", "当前版本不支持自动压缩"], ["zh-TW", "目前版本不支援自動壓縮"]]) {
    await navigate(app, locale);
    await clickElement(app.page, "[data-tool-entry=settings]");
    await clickElement(app.page, "[data-testid=settings-nav-general]");
    await until(() => app.page.evaluate("!!document.querySelector('[data-testid=compaction-section]')"), "compaction preferences shown");
    const state = await app.page.evaluate(`(() => {
      const section=document.querySelector('[data-testid=compaction-section]');
      const controls=[...section.querySelectorAll('button,input,select')];
      return {notice:section.querySelector('[role=status]')?.textContent ?? '',controls:controls.length,allDisabled:controls.every(e=>e.matches(':disabled'))};
    })()`);
    assert.ok(state.notice.includes(notice), `${locale}: unsupported automation must be stated`);
    assert.ok(state.controls > 0, "saved preferences remain inspectable");
    assert.equal(state.allDisabled, true, "unavailable preferences cannot be edited");
    assert.deepEqual((await app.client.command("get_config")).compaction, before.compaction);
  }
}));

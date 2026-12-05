// 职责：实测快捷键侧栏、管理路由与长稳过程的浏览器状态。
// 边界与依赖：生产前端和真实服务，直接复用现有视觉与长稳夹具。
// 核心不变量：焦点、草稿、尺寸来自 DOM 实测；长稳对话与终端均真正执行。
import assert from "node:assert/strict";
import { withApp, navigate, typeText, composer, pressKey, until } from "../../app-eval/fixture.mjs";
import { stability } from "../../app-eval/stability.mjs";
import { terminalInteraction } from "../../app-eval/terminal.mjs";
import { record } from "./execution.mjs";
import { capture } from "./account.mjs";
export async function sidebar(ctx) {
  return withApp(ctx.id, async app => {
    await navigate(app);
    await typeText(app.page, composer, "sidebar-focus-preserved");
    const modifier = process.platform === "darwin" ? 4 : 2;
    await pressKey(app.page, "b", "KeyB", modifier);
    await until(() => app.page.evaluate(`document.querySelector('[data-testid=sidebar-rail]')?.getBoundingClientRect().width === 50`), "shortcut collapses to 50px");
    assert.equal(await app.page.evaluate(`document.querySelector(${JSON.stringify(composer)}).value`), "sidebar-focus-preserved");
    await pressKey(app.page, "b", "KeyB", modifier);
    await until(() => app.page.evaluate(`!document.querySelector('[data-testid=sidebar-rail]')`), "shortcut expands sidebar");
    assert.equal(await app.page.evaluate(`document.activeElement === document.querySelector(${JSON.stringify(composer)})`), true);
    return { ...await record(ctx, { railWidth: 50, draft: "sidebar-focus-preserved", focused: true }, { railWidth: 50 }), screenshot: await capture(ctx, app.page, "sidebar") };
  });
}
export async function routes(ctx) {
  return withApp(ctx.id, async app => {
    const views = [];
    for (const route of ["/apps", "/integrations", "/skills"]) {
      await navigate(app, "en", route);
      assert.equal(await app.page.evaluate("location.pathname"), route);
      const text = await app.page.evaluate(`document.querySelector('[data-testid=entity-view]').innerText`);
      assert.ok(text.length > 10);
      views.push({ route, text, screenshot: await capture(ctx, app.page, route.slice(1)) });
    }
    return record(ctx, views, { routes: views.length });
  });
}
export async function stress(ctx) {
  const conversations = await stability();
  const terminals = await terminalInteraction(10);
  assert.equal(conversations.turns.length, 20);
  assert.equal(terminals.rounds.length, 10);
  const values = conversations.rss.map(r => r.kb);
  return record(ctx, { conversations, terminals, boundary: "两个独立应用夹具依次运行；RSS 对话曲线和 PTY 回收结果分别记录" },
    { conversations: 20, terminals: 10, rssStartKb: values[0], rssPeakKb: Math.max(...values), rssEndKb: values.at(-1) });
}

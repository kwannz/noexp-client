// 职责：实测快捷键侧栏、管理路由与长稳过程的浏览器状态。
// 边界与依赖：生产前端和真实服务，直接复用现有视觉与长稳夹具。
// 核心不变量：焦点、草稿、尺寸来自 DOM 实测；长稳对话与终端均真正执行。
import assert from "node:assert/strict";
import path from "node:path";
import { copyFile } from "node:fs/promises";
import { withApp, navigate, typeText, composer, pressKey, until, repo } from "../../app-eval/fixture.mjs";
import { stability } from "../../app-eval/stability.mjs";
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
    const role = { id: "bench-role", name: "Bench role original", description: "Scoped review", systemPrompt: "Review only the supplied workspace.", allowedTools: [], maxToolSteps: 3, maxDurationSecs: 30, updatedAt: new Date().toISOString() };
    await app.client.command("save_custom_role", { role });
    assert.ok((await app.client.command("list_agent_roles")).some(item => item.id === role.id && item.name === role.name));
    await app.client.command("save_custom_role", { role: { ...role, name: "Bench role revised" } });
    const entry = path.join(ctx.scratch, "route-plugin.mjs");
    await copyFile(path.join(repo, "examples/mcp-demo-plugin/server.mjs"), entry);
    const manifest = { id: "route-plugin", name: "Route integration", version: "0.1.0", description: "Managed route contract", command: process.execPath, args: [entry], entryPath: entry, envAllowlist: [], manifestHash: "", entryHash: "" };
    await app.client.command("register_plugin_manifest", { manifest });
    await app.client.command("register_plugin_manifest", { manifest: { ...manifest, description: "Revised managed integration" } });
    for (const route of ["/apps", "/integrations", "/skills"]) {
      await navigate(app, "en", route);
      assert.equal(await app.page.evaluate("location.pathname"), route);
      const text = await app.page.evaluate(`document.querySelector('[data-testid=entity-view]').innerText`);
      assert.ok(text.length > 10);
      if (route === "/apps") assert.match(text, /Bench role revised/);
      if (route === "/integrations") assert.match(text, /Route integration/);
      views.push({ route, text, screenshot: await capture(ctx, app.page, route.slice(1)) });
    }
    await app.client.command("delete_custom_role", { roleId: role.id });
    assert.equal((await app.client.command("list_agent_roles")).some(item => item.id === role.id), false);
    await app.client.command("delete_plugin", { pluginId: manifest.id });
    assert.equal((await app.client.command("list_plugins")).some(item => item.manifest.id === manifest.id), false);
    return record(ctx, views, { routes: views.length, roleCrud: true, pluginCrud: true });
  });
}
export async function stress(ctx) {
  const conversations = await stability({ terminalRounds: 10 });
  assert.equal(conversations.turns.length, 20);
  assert.equal(conversations.terminals.length, 10);
  const values = conversations.rss.map(r => r.kb);
  return record(ctx, conversations,
    { conversations: 20, terminals: 10, rssStartKb: values[0], rssPeakKb: Math.max(...values), rssEndKb: values.at(-1) });
}

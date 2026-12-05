// 职责：SUB2API-ADAPT-SYNC-02 验证网关元数据经真实服务进入聊天与设置选择器。
// 边界与依赖：使用真实 HTTP 协议对端、SQLite、pi 与独立 Chromium，不替换产品代码。
// 核心不变量：选择器只提供可执行档位，默认档位实际进入上游请求，未知工作流明确显示。
import assert from "node:assert/strict";
import test from "node:test";
import { withApp, navigate, clickElement, until } from "../bench/app-eval/fixture.mjs";
import { newConversation } from "../bench/lib/group.mjs";

test("SUB2API-ADAPT-SYNC-02 model-specific pills, settings and default request effort", { timeout: 120000 }, () => withApp("reasoning-metadata", async (app) => {
  const id = "gpt-6.1-terra";
  app.gateway.on("__models__", { jsonBody: { data: [{ id,
    supported_reasoning_efforts: ["low", "xhigh", "max", "ultra"], default_reasoning_effort: "xhigh",
  }] } });
  const models = await app.client.command("sync_gateway_models");
  assert.deepEqual(models[0].supportedEfforts, ["default", "low", "xhigh", "max"]);
  assert.equal(models[0].defaultEffort, "xhigh");
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    await navigate(app, locale);
    await clickElement(app.page, "[data-testid=reasoning-effort-pill]");
    await until(() => app.page.evaluate("!!document.querySelector('[data-testid=reasoning-effort-menu]')"), "effort menu opens");
    const menu = await app.page.evaluate(`(() => {
      const el = document.querySelector('[data-testid=reasoning-effort-menu]');
      return { text: el.innerText, options: [...el.querySelectorAll('button')].map(b => b.dataset.testid) };
    })()`);
    assert.deepEqual(menu.options, ["default", "low", "xhigh", "max"].map(e => `reasoning-effort-option-${e}`));
    assert.match(menu.text, /ultra/);
    await clickElement(app.page, "[data-testid=reasoning-effort-option-low]");
    assert.equal(await app.page.evaluate("document.querySelector('[data-testid=reasoning-effort-pill]').dataset.reasoningEffort"), "low");
    await clickElement(app.page, "[data-tool-entry=settings]");
    await until(() => app.page.evaluate("!!document.querySelector('[data-testid=model-routing-section]')"), "settings routing opens");
    assert.equal(await app.page.evaluate("document.querySelectorAll('[data-testid=model-routing-section] button').length"), 6);
    assert.match(await app.page.evaluate("document.querySelector('[data-testid=model-routing-section]').innerText"), /ultra/);
  }
  let observedEffort;
  app.gateway.on("metadata-default", (request) => {
    observedEffort = request.body?.reasoning?.effort;
    return { text: "confirmed reasoning metadata" };
  });
  const conv = await newConversation(app, "metadata default", id);
  const sent = await app.client.send(conv.id, "[[metadata-default]] confirm", { model: id, reasoningEffort: "default" });
  assert.ok(sent.started);
  assert.ok(await app.client.waitTerminal(sent.started.runId, 30000));
  assert.equal(observedEffort, "xhigh");
}));

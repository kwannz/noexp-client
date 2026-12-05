// 职责：复用设置草稿的真实浏览器回归与应用层验收流程。
// 边界与依赖：实际服务、SQLite 和 Chromium；只使用独立临时目录。
// 核心不变量：未保存规则可恢复，凭据不入浏览器存储，放弃后不复活。
import assert from "node:assert/strict";
import { clickElement, composer, navigate, pressKey, screenshot, typeText, until, withApp } from "../../bench/app-eval/fixture.mjs";

export async function settingsDraftReload() {
  return withApp("settings-draft", async (app) => {
    const { page, client } = app;
    await navigate(app);
    const before = await client.command("get_config");
    await clickElement(page, '[data-tool-entry=settings]');
    const selector = '[data-testid=settings-modal] textarea';
    await until(() => page.evaluate(`!!document.querySelector(${JSON.stringify(selector)})`), "settings draft input");
    const text = "APP-QA unsaved rules survive reload 你好";
    await typeText(page, selector, text);
    await pressKey(page, "Escape", "Escape");
    await until(() => page.evaluate("!!document.querySelector('[data-testid=settings-modal] [role=alert]')"), "Escape protects a dirty draft");
    await clickElement(page, '[data-testid=settings-modal] [role=alert] button:first-child');
    const beforeReload = await page.evaluate(`document.querySelector(${JSON.stringify(selector)}).value`);
    await navigate(app);
    await clickElement(page, '[data-tool-entry=settings]');
    await until(() => page.evaluate(`!!document.querySelector(${JSON.stringify(selector)})`), "settings reopened after reload");
    const restored = await page.evaluate(`document.querySelector(${JSON.stringify(selector)}).value`);
    await screenshot(page, "settings-draft-after-reload");
    assert.equal(restored, beforeReload, "APP-QA-SETTINGS-DRAFT-01: reload must keep the uncommitted rules draft");
    assert.equal((await client.command("get_config")).globalUserRules, before.globalUserRules, "keeping a draft must not save config");
    const keyInput = '[data-testid=settings-modal] input[type=password]';
    await typeText(page, keyInput, "app_eval_credential_only_in_memory");
    assert.equal(await page.evaluate("JSON.stringify({ ...sessionStorage, ...localStorage }).includes('app_eval_credential_only_in_memory')"), false, "credentials must never enter browser storage");
    const dialog = Promise.withResolvers();
    const off = page.on("Page.javascriptDialogOpening", dialog.resolve);
    const reload = page.call("Page.reload");
    assert.equal((await dialog.promise).type, "beforeunload", "volatile credential changes require a browser reload confirmation");
    await page.call("Page.handleJavaScriptDialog", { accept: false });
    await reload; off();
    assert.equal(await page.evaluate(`document.querySelector(${JSON.stringify(selector)}).value`), beforeReload, "cancelling reload keeps the draft");
    await page.evaluate(`document.querySelector(${JSON.stringify(keyInput)}).select()`);
    await pressKey(page, "Backspace", "Backspace");
    await pressKey(page, "Escape", "Escape");
    await until(() => page.evaluate("!!document.querySelector('[data-testid=settings-modal] [role=alert]')"), "discard request");
    await clickElement(page, '[data-testid=settings-modal] [role=alert] button:nth-child(2)');
    await until(() => page.evaluate("!document.querySelector('[data-testid=settings-modal]')"), "explicit discard closes settings");
    await navigate(app);
    await clickElement(page, '[data-tool-entry=settings]');
    await until(() => page.evaluate(`!!document.querySelector(${JSON.stringify(selector)})`), "settings after discard");
    assert.equal(await page.evaluate(`document.querySelector(${JSON.stringify(selector)}).value`), before.globalUserRules, "discarded draft must not return on reload");
    assert.ok(await page.evaluate(`!!document.querySelector(${JSON.stringify(composer)})`));
    return { restored: true, configUnchanged: true };
  });
}

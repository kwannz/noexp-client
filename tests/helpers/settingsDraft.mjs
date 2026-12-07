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
    const modal = "[data-testid=settings-modal]";
    const selector = `${modal} textarea`;
    const instructionsTab = `${modal} [data-testid=settings-nav-instructions]`;
    const accountTab = `${modal} [data-testid=settings-nav-account]`;
    const showInstructions = async () => {
      await clickElement(page, instructionsTab);
      await until(() => page.evaluate(`!!document.querySelector(${JSON.stringify(selector)})`), "settings instructions editor");
    };
    const showAccount = async () => {
      await clickElement(page, accountTab);
      await until(() => page.evaluate(`!!document.querySelector('[data-testid=settings-modal] input[type=password]')`), "settings account credential input");
    };
    await clickElement(page, '[data-tool-entry=settings]');
    await showInstructions();
    const text = "APP-QA unsaved rules survive reload 你好";
    await typeText(page, selector, text);
    await pressKey(page, "Escape", "Escape");
    await until(() => page.evaluate("!!document.querySelector('[data-testid=settings-modal] [role=alert]')"), "Escape protects a dirty draft");
    // The discard banner is global to the modal: switching categories must not hide it or lose the draft.
    await clickElement(page, `${modal} [data-testid=settings-nav-general]`);
    await until(() => page.evaluate("!!document.querySelector('[data-testid=settings-modal] [role=alert] button:nth-child(2)')"), "discard banner remains visible after switching categories");
    await showInstructions();
    await clickElement(page, '[data-testid=settings-modal] [role=alert] button:first-child');
    const beforeReload = await page.evaluate(`document.querySelector(${JSON.stringify(selector)}).value`);
    await navigate(app);
    await clickElement(page, '[data-tool-entry=settings]');
    await showInstructions();
    const restored = await page.evaluate(`document.querySelector(${JSON.stringify(selector)}).value`);
    await screenshot(page, "settings-draft-after-reload");
    assert.equal(restored, beforeReload, "APP-QA-SETTINGS-DRAFT-01: reload must keep the uncommitted rules draft");
    assert.equal((await client.command("get_config")).globalUserRules, before.globalUserRules, "keeping a draft must not save config");
    await navigate(app, "en", "/apps");
    const history = await page.call("Page.getNavigationHistory");
    assert.ok(history.currentIndex > 0, "two application routes create real browser history");
    for (const entry of history.entries.slice(history.currentIndex - 1, history.currentIndex + 1)) assert.ok(entry.url.startsWith(app.server.baseUrl), "history must remain inside the application");
    for (const index of [history.currentIndex - 1, history.currentIndex]) {
      let navigated = false;
      const stop = page.on("Page.frameNavigated", ({ frame }) => { if (!frame.parentId) navigated = true; });
      try {
        await page.call("Page.navigateToHistoryEntry", { entryId: history.entries[index].id });
        await until(() => navigated, "browser back/forward navigation committed");
        await until(() => page.evaluate("!!document.querySelector('[data-tool-entry=settings]')"), "settings entry after history navigation");
        if (!await page.evaluate("!!document.querySelector('[data-testid=settings-modal]')")) await clickElement(page, '[data-tool-entry=settings]');
        await showInstructions();
        assert.equal(await page.evaluate(`document.querySelector(${JSON.stringify(selector)}).value`), beforeReload, "back/forward keeps unsaved preferences");
      } finally { stop(); }
    }
    const keyInput = `${modal} input[type=password]`;
    await showAccount();
    await until(() => page.evaluate(`!document.querySelector(${JSON.stringify(keyInput)})?.disabled`), "account refresh releases credential input");
    await clickElement(page, keyInput);
    await typeText(page, keyInput, "app_eval_credential_only_in_memory");
    assert.equal(await page.evaluate("JSON.stringify({ ...sessionStorage, ...localStorage }).includes('app_eval_credential_only_in_memory')"), false, "credentials must never enter browser storage");
    assert.equal(await page.evaluate(`document.querySelector(${JSON.stringify(keyInput)}).value`), "app_eval_credential_only_in_memory", "actual credential input was accepted");
    let dialog;
    const off = page.on("Page.javascriptDialogOpening", (event) => { dialog = event; });
    const reload = page.call("Page.reload").then(() => null, (error) => error);
    try {
      assert.equal((await until(() => dialog, "volatile credential reload confirmation", 3000)).type, "beforeunload");
      await page.call("Page.handleJavaScriptDialog", { accept: false });
      const reloadError = await reload;
      if (reloadError) throw reloadError;
    } finally { off(); }
    await showInstructions();
    assert.equal(await page.evaluate(`document.querySelector(${JSON.stringify(selector)}).value`), beforeReload, "cancelling reload keeps the draft");
    await showAccount();
    await page.evaluate(`document.querySelector(${JSON.stringify(keyInput)}).select()`);
    await pressKey(page, "Backspace", "Backspace");
    await pressKey(page, "Escape", "Escape");
    await until(() => page.evaluate("!!document.querySelector('[data-testid=settings-modal] [role=alert]')"), "discard request");
    await clickElement(page, '[data-testid=settings-modal] [role=alert] button:nth-child(2)');
    await until(() => page.evaluate("!document.querySelector('[data-testid=settings-modal]')"), "explicit discard closes settings");
    await navigate(app);
    await clickElement(page, '[data-tool-entry=settings]');
    await showInstructions();
    assert.equal(await page.evaluate(`document.querySelector(${JSON.stringify(selector)}).value`), before.globalUserRules, "discarded draft must not return on reload");
    assert.ok(await page.evaluate(`!!document.querySelector(${JSON.stringify(composer)})`));
    return { restored: true, backAndForwardRestored: true, configUnchanged: true };
  });
}

// 职责：真实键盘选择文件、目录和 Git 差异，并核验中文组合输入不误提交。
// 边界与依赖：实际工作区索引、Git、生产 Composer 与 Chromium 输入管线。
// 核心不变量：补全产生真实附件；组合输入的 Enter 不创建运行或模型请求。
import assert from "node:assert/strict";
import { writeFile } from "node:fs/promises";
import path from "node:path";
import { makeWorkspace, bindWorkspace } from "../lib/tools.mjs";
import { selectHistoryItem } from "../../tests/helpers/chromium.mjs";
import { withApp, navigate, typeText, composer, clickElement, pressKey, until, screenshot } from "./fixture.mjs";

export async function mentionsInput() {
  return withApp("mentions-input", async (app) => {
    const root = makeWorkspace(app.tmpRoot, "mention-workspace", { "src/important.rs": "fn original() {}\n", "src/other.rs": "fn other() {}\n" });
    await writeFile(path.join(root, "src/important.rs"), "fn changed() {}\n");
    const chat = await app.client.command("create_conversation", { title: "File and folder keyboard mentions" });
    await bindWorkspace(app, chat.id, root, "collaborate");
    await navigate(app);
    await selectHistoryItem(app.page, chat.title);
    await until(() => app.page.evaluate(`!!document.querySelector(${JSON.stringify(composer)})`), "selected chat composer");
    const attached = [];
    for (const [query, label] of [["@file:simrs", "src/important.rs"], ["@folder:src", "src"], ["@diff", "@diff / @git"], ["@git", "@diff / @git"]]) {
      await app.page.evaluate(`document.querySelector(${JSON.stringify(composer)}).select()`);
      await typeText(app.page, composer, query);
      await until(() => app.page.evaluate(`[...document.querySelectorAll('[data-testid=composer-mention-menu] [data-label]')].some(e => e.textContent.trim() === ${JSON.stringify(label)})`), `actual ${query} candidate`);
      // Move away and back through the real selection keyboard path, then insert.
      await pressKey(app.page, "ArrowDown", "ArrowDown");
      await pressKey(app.page, "ArrowUp", "ArrowUp");
      await pressKey(app.page, "Enter", "Enter");
      await until(() => app.page.evaluate("!!document.querySelector('button[aria-label=\"Remove attachment\"]')"), `real ${query} attachment`);
      attached.push(query);
      await clickElement(app.page, 'button[aria-label="Remove attachment"]');
    }
    await app.page.evaluate(`document.querySelector(${JSON.stringify(composer)}).select()`);
    await pressKey(app.page, "Backspace", "Backspace");
    const before = (await app.client.command("get_conversation_tree", { conversationId: chat.id })).activePath.length;
    const requestsBefore = app.gateway.requests.length;
    await app.page.evaluate(`document.querySelector(${JSON.stringify(composer)}).addEventListener('keydown', e => { window.appEvalCompositionKey = {isComposing:e.isComposing,key:e.key,keyCode:e.keyCode}; }, {once:true})`);
    await app.page.call("Input.imeSetComposition", { text: "中文输入", selectionStart: 4, selectionEnd: 4 });
    await app.page.call("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    await app.page.call("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
    const compositionKey = await app.page.evaluate("window.appEvalCompositionKey");
    assert.equal(compositionKey.isComposing, true, "real browser composition flag must be observed");
    assert.equal((await app.client.command("get_conversation_tree", { conversationId: chat.id })).activePath.length, before);
    assert.equal(app.gateway.requests.length, requestsBefore);
    assert.ok(await app.page.evaluate(`document.querySelector(${JSON.stringify(composer)}).value.includes('中文输入')`));
    await screenshot(app.page, "mentions-ime-keeps-draft");
    await app.page.call("Input.imeSetComposition", { text: "", selectionStart: 0, selectionEnd: 0 });
    return { attached, compositionKey, composingEnterCreatedRun: false };
  });
}

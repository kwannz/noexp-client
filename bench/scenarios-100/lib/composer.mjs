// 职责：在真实浏览器中验证发送传输失败后的草稿、附件及重试。
// 边界与依赖：只通过 CDP 中止一次真实网络请求，后续重试走真实服务与 pi。
// 核心不变量：失败不得清空输入，成功重试必须把实际文件内容送达网关。
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { withApp, navigate, composer, typeText, pressKey, until, clickElement } from "../../app-eval/fixture.mjs";
import { makeWorkspace, bindWorkspace } from "../../lib/tools.mjs";
import { interceptFetch, selectHistoryItem } from "../../../tests/helpers/chromium.mjs";
import { record } from "./execution.mjs";

export async function failedSendRetry(ctx) {
  return withApp(ctx.id, async app => {
    const marker = `FILE_${randomUUID()}`, draft = `[[${ctx.id}]] retain this draft`;
    const root = makeWorkspace(app.tmpRoot, "retry-workspace", { "notes.md": marker });
    const chat = await app.client.command("create_conversation", { title: "Send failure with attachment" });
    await bindWorkspace(app, chat.id, root, "plan");
    app.gateway.state.captureText = true;
    app.gateway.on(ctx.id, { chunks: ["RETRY_COMPLETED"] });
    let aborted = 0, attachmentRead = false;
    // PURGE-MERGE-SEND-01: Fetch.enable can acknowledge before the first request is paused.
    // Arm before navigation; the real attachment read proves interception is active before sending.
    const interception = await interceptFetch(app.page, [{ urlPattern: "*/api/command", requestStage: "Request" }], async event => {
      const cmd = event.request.postData && JSON.parse(event.request.postData).cmd;
      if (cmd === "send_message") {
        await app.page.call("Fetch.failRequest", { requestId: event.requestId, errorReason: "ConnectionReset" });
        aborted++;
      } else {
        await app.page.call("Fetch.continueRequest", { requestId: event.requestId });
        if (cmd === "read_workspace_mention") attachmentRead = true;
      }
    });
    try {
      await navigate(app); await selectHistoryItem(app.page, chat.title);
      await until(() => app.page.evaluate(`!!document.querySelector(${JSON.stringify(composer)})`), "selected workspace composer has loaded");
      await typeText(app.page, composer, "@file:notes");
      await until(() => app.page.evaluate(`document.querySelector('[data-testid="composer-mention-menu"]')?.innerText.includes('notes.md')`), "real file suggestion");
      await pressKey(app.page, "Enter", "Enter");
      await until(() => app.page.evaluate(`!!document.querySelector('button[aria-label="Remove attachment"]')`), "real file attached");
      await typeText(app.page, composer, draft);
      const originalDraft = await app.page.evaluate(`document.querySelector(${JSON.stringify(composer)}).value`);
      const originalAttachment = await app.page.evaluate(`document.querySelector('button[aria-label="Remove attachment"]').parentElement.innerText`);
      await until(() => { interception.check(); return attachmentRead; }, "real attachment request passed through the active interception");
      await pressKey(app.page, "Enter", "Enter");
      await until(() => aborted === 1, "one actual send was interrupted by the browser network stack");
      await until(() => app.page.evaluate(`!document.querySelector(${JSON.stringify(composer)})?.disabled`), "failed send becomes editable");
      assert.equal(await app.page.evaluate(`document.querySelector(${JSON.stringify(composer)}).value`), originalDraft);
      assert.equal(await app.page.evaluate(`document.querySelector('button[aria-label="Remove attachment"]')?.parentElement.innerText`), originalAttachment);
      assert.equal(app.gateway.byTag(ctx.id).length, 0, "interrupted send must not reach the gateway");
      await interception.stop();
      await clickElement(app.page, '.workspace-composer button[aria-label="Send message"]');
      await until(() => app.gateway.byTag(ctx.id).length === 1, "retry reaches the real gateway once");
      await until(() => app.page.evaluate(`document.body.innerText.includes('RETRY_COMPLETED')`), "retry completes in chat");
      assert.ok(app.gateway.byTag(ctx.id)[0].allText.includes(marker), "file bytes actually reach pi and the gateway");
      assert.equal(await app.page.evaluate(`document.querySelector(${JSON.stringify(composer)}).value`), "");
      return record(ctx, { interruptedRequests: aborted, retainedDraft: originalDraft, attachment: originalAttachment, retry: app.gateway.byTag(ctx.id) }, { interrupted: aborted, successfulRequests: 1 });
    } finally { await interception.stop(); }
  });
}

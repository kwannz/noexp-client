// 职责：验证 CODE-AUDIT-01-CANCEL 在真实浏览器取消失败后继续接收回复。
// 边界与依赖：真实应用和 pi，仅模型对端使用环回协议；修改 Origin 让真实服务端拒绝取消。
// 核心不变量：失败取消保留停止按钮，后续文本与终态必须显示，全部资源使用临时目录。
import assert from "node:assert/strict";
import test from "node:test";
import { withApp, navigate, composer, typeText, clickElement, until } from "../bench/app-eval/fixture.mjs";

test("CODE-AUDIT-01-CANCEL rejected cancellation retains Stop and accepts the real completion", { timeout: 60000 }, () => withApp("audit-cancel", async (app) => {
  let release;
  const resumed = new Promise((resolve) => { release = resolve; });
  app.gateway.on("AUDIT_CANCEL", () => ({ chunks: ["AUDIT_BEFORE_CANCEL", " AUDIT_AFTER_CANCEL"], pauseBeforeChunk: { index: 1, resume: resumed } }));
  await navigate(app);
  const stop = '.workspace-composer button[aria-label="Stop response"]';
  const send = '.workspace-composer button[aria-label="Send message"]';
  let intercepted = 0;
  let interceptionError;
  const unsubscribe = app.page.on("Fetch.requestPaused", (event) => {
    const command = event.request.postData ? JSON.parse(event.request.postData) : null;
    const args = { requestId: event.requestId };
    if (command?.cmd === "cancel_run") {
      intercepted++;
      args.headers = Object.entries(event.request.headers)
        .filter(([name]) => name.toLowerCase() !== "origin")
        .map(([name, value]) => ({ name, value }));
      args.headers.push({ name: "Origin", value: "http://invalid-origin.example" });
    }
    app.page.call("Fetch.continueRequest", args).catch((error) => { interceptionError = error; });
  });
  await app.page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Request" }] });
  try {
    await typeText(app.page, composer, "[[AUDIT_CANCEL]] Continue after cancellation fails.");
    await clickElement(app.page, send);
    await until(() => app.page.evaluate('document.body.innerText.includes("AUDIT_BEFORE_CANCEL")'), "real first chunk");
    await clickElement(app.page, stop);
    await until(() => app.page.evaluate('document.body.innerText.includes("Origin header")'), "real cancellation rejection is visible");
    assert.equal(intercepted, 1);
    assert.equal(await app.page.evaluate(`!!document.querySelector(${JSON.stringify(stop)})`), true,
      "a rejected request did not stop the running backend");
    release();
    await until(() => app.page.evaluate('document.body.innerText.includes("AUDIT_BEFORE_CANCEL AUDIT_AFTER_CANCEL")'), "remaining real reply is rendered");
    await until(() => app.page.evaluate(`!document.querySelector(${JSON.stringify(stop)})`), "confirmed completion removes Stop");
    assert.equal(interceptionError, undefined);
  } finally {
    release();
    await app.page.call("Fetch.disable");
    unsubscribe();
  }
}));

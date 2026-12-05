// 职责：逐一触发真实网关拒绝码并核验聊天内恢复动作。
// 边界与依赖：外部网关通过真实 HTTP 拒绝，客户端、pi 与生产浏览器原样运行。
// 核心不变量：每个码均有真实请求和终态；不支持自动恢复的错误不能显示错误的动作。
import assert from "node:assert/strict";
import { withApp, navigate, until } from "../../app-eval/fixture.mjs";
import { selectHistoryItem } from "../../../tests/helpers/chromium.mjs";
import { runTracked } from "../../lib/group.mjs";
import { record } from "./execution.mjs";
import { capture, withAccount } from "./account.mjs";

export async function gatewayErrorMatrix(ctx) {
  const cases = [
    ["NET-050", { code: "API_KEY_REQUIRED" }, "sign_in"],
    ["NET-051", { code: "INVALID_API_KEY" }, "open_settings"],
    ["NET-052", { code: "API_KEY_DISABLED" }, "open_settings"],
    ["NET-053", { code: "API_KEY_EXPIRED" }, "sign_in"],
    ["NET-054", { code: "USER_INACTIVE" }, null],
    ["NET-055", { code: "INSUFFICIENT_BALANCE" }, "top_up"],
    ["NET-056", { code: "GROUP_NOT_ALLOWED" }, null],
    ["NET-057", { code: "ACCESS_DENIED" }, null],
    ["NET-058", { error: { code: "billing_error" } }, "top_up"],
    ["NET-059", { error: { code: "insufficient_quota" } }, "top_up"],
  ];
  return withApp(ctx.id, async app => {
    const observations = [];
    await navigate(app);
    for (const [code, body, expectedAction] of cases) {
      const tag = `${ctx.id}-${code}`;
      app.gateway.on(tag, { status: 403, rawBody: JSON.stringify(body) });
      const chat = await app.client.command("create_conversation", { title: code });
      await navigate(app); await selectHistoryItem(app.page, code);
      const turn = await runTracked(app, { tag, conversationId: chat.id, settleMs: 0 });
      assert.deepEqual(turn.summary.terminalPhases, ["failed"]);
      await until(() => app.page.evaluate(`document.querySelector('[data-testid="chat-turn-error-card"]')?.dataset.errorCode === ${JSON.stringify(code)}`), `${code} visible in chat`);
      const action = await app.page.evaluate(`document.querySelector('[data-testid="chat-error-recovery-cta"]')?.dataset.recoveryKind ?? null`);
      assert.equal(action, expectedAction, `${code} recovery action`);
      assert.equal(app.gateway.byTag(tag).length, 1, `${code} must not silently retry`);
      if (action === "top_up") assert.equal(await app.page.evaluate(`document.querySelector('[data-testid="chat-error-recovery-cta"]').href`), "https://ai.noexp.net/purchase");
      observations.push({ code, action, requests: 1, events: app.client.runEvents(turn.runId), screenshot: await capture(ctx, app.page, code) });
      await record(ctx, observations, { errorCodes: observations.length });
    }
    return record(ctx, observations, { errorCodes: observations.length });
  });
}
export async function signedOutAccountError(ctx) {
  return withAccount(ctx, async app => {
    const response = await app.client.commandRaw("noexp_account_refresh");
    assert.ok(response.status >= 400);
    assert.match(response.text, /ACC-006/);
    assert.equal(await app.page.evaluate(`!!document.querySelector('[data-testid="home-sign-in-btn"]')`), true);
    return { ...await record(ctx, { response: response.json }, { errorStatus: response.status }, "ACC-006 来自实际账户刷新，未登录 Hero 提供登录入口；聊天内账户过期恢复需真实 OAuth 过期环境"), status: "PASS_LOCAL_CONTRACT" };
  });
}

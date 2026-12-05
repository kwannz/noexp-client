// 职责：验证鼠标按下期间会话就绪更新不会替换 Stop 并吞掉取消。
// 边界与依赖：真实 PTY 与浏览器，CDP 仅暂缓会话轮询的实际网络请求。
// 核心不变量：同一个停止按钮跨就绪转换保留，释放鼠标即回收原进程。
import assert from "node:assert/strict";
import test from "node:test";
import { clickButton, interceptFetch } from "./helpers/chromium.mjs";
import { withApp, navigate, typeText, clickElement, until } from "../bench/app-eval/fixture.mjs";
import { openTerminal } from "../bench/app-eval/terminal.mjs";
import { makeWorkspace, bindWorkspace } from "../bench/lib/tools.mjs";

const pane = "[data-testid=interactive-terminal]";
test("APP-QA-PTY-STOP-01 Stop survives session readiness between mouse down and up", { timeout: 60000 }, () => withApp("terminal-stop-ready", async (app) => {
  const root = makeWorkspace(app.tmpRoot, "stop-workspace", { "notes.txt": "PTY stop\n" });
  const chat = await app.client.command("create_conversation", { title: "Stable terminal Stop" });
  await bindWorkspace(app, chat.id, root, "collaborate");
  await navigate(app);
  await openTerminal(app, chat);
  const held = [];
  const interception = await interceptFetch(app.page, [{ urlPattern: "*/api/command", requestStage: "Request" }], async ({ requestId, request }) => {
    if (request.postData && JSON.parse(request.postData).cmd === "list_terminal_sessions") held.push(requestId);
    else await app.page.call("Fetch.continueRequest", { requestId });
  });
  let point;
  try {
    await typeText(app.page, `${pane} input`, "printf 'READY-STOP\\n'; exec sleep 60");
    await clickElement(app.page, `${pane} form button[type=submit]`);
    await until(async () => (await app.client.command("list_pending_asks")).length > 0, "actual approval");
    await clickButton(app.page, "body", "Approve once");
    const session = await until(async () => (await app.client.command("list_terminal_sessions"))[0], "real session starts");
    await until(() => app.client.events.some((event) => event.event === "terminal:stream_chunk" && event.payload.execId === session.execId && event.payload.chunk.includes("READY-STOP")), "shell ready");
    await until(() => held.length > 0, "actual session poll is paused");
    point = await app.page.evaluate(`(() => {
      const button=[...document.querySelectorAll('${pane} button')].find(b=>b.textContent.trim()==='Stop');
      window.stopBeforeReady=button; const r=button.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2};
    })()`);
    await app.page.call("Input.dispatchMouseEvent", { type: "mousePressed", button: "left", clickCount: 1, ...point });
    for (const requestId of held) await app.page.call("Fetch.continueRequest", { requestId });
    await interception.stop();
    await until(() => app.page.evaluate(`!!document.querySelector('${pane} select option[value="${session.execId}"]')`), "UI receives real session");
    const retained = await app.page.evaluate(`window.stopBeforeReady === [...document.querySelectorAll('${pane} button')].find(b=>b.textContent.trim()==='Stop')`);
    await app.page.call("Input.dispatchMouseEvent", { type: "mouseReleased", button: "left", clickCount: 1, ...point });
    point = null;
    assert.equal(retained, true, "readiness must preserve the pressed Stop control");
    await until(async () => (await app.client.command("list_terminal_sessions")).length === 0, "mouse release stops and reaps the PTY");
  } finally {
    await interception.stop();
    if (point) await app.page.call("Input.dispatchMouseEvent", { type: "mouseReleased", button: "left", clickCount: 1, ...point });
  }
}));

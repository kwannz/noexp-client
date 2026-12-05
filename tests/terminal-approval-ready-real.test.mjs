// 职责：验证真实终端审批前不会控制尚未创建的 PTY。
// 边界与依赖：真实浏览器、AskGate、服务和本地 shell，所有数据位于临时目录。
// 核心不变量：申请执行与会话就绪分开；审批和尺寸同步不得留下虚假失败提示。
import assert from "node:assert/strict";
import test from "node:test";
import { clickButton } from "./helpers/chromium.mjs";
import { withApp, navigate, typeText, clickElement, until } from "../bench/app-eval/fixture.mjs";
import { openTerminal } from "../bench/app-eval/terminal.mjs";
import { makeWorkspace, bindWorkspace } from "../bench/lib/tools.mjs";

const pane = "[data-testid=interactive-terminal]";
test("APP-QA-PTY-READY-01 pending approval never resizes a missing PTY", { timeout: 60000 }, () => withApp("terminal-approval-ready", async (app) => {
  const commands = [];
  app.page.on("Network.requestWillBeSent", ({ request }) => {
    if (request.url.endsWith("/api/command") && request.postData) commands.push(JSON.parse(request.postData));
  });
  const root = makeWorkspace(app.tmpRoot, "approval-workspace", { "notes.txt": "PTY readiness\n" });
  const chat = await app.client.command("create_conversation", { title: "PTY approval readiness" });
  await bindWorkspace(app, chat.id, root, "collaborate");
  await navigate(app);
  await openTerminal(app, chat);
  await typeText(app.page, `${pane} input`, "printf 'READY-PROBE\\n'; cat");
  await clickElement(app.page, `${pane} form button[type=submit]`);
  await until(async () => (await app.client.command("list_pending_asks")).length > 0, "real approval pending");
  await app.page.evaluate("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))");
  assert.deepEqual(await app.client.command("list_terminal_sessions"), [], "approval does not launch a process");
  assert.deepEqual(commands.filter((command) => command.cmd === "resize_terminal"), [], "pending execution is not a ready PTY");
  assert.equal(await app.page.evaluate(`document.querySelector('${pane} [role=alert]')?.textContent ?? ''`), "");
  await clickButton(app.page, "body", "Approve once");
  const session = await until(async () => (await app.client.command("list_terminal_sessions"))[0], "PTY starts after approval");
  await until(() => app.client.events.some((event) => event.event === "terminal:stream_chunk" && event.payload.execId === session.execId && event.payload.chunk.includes("READY-PROBE")), "real shell output");
  await until(() => commands.some((command) => command.cmd === "resize_terminal" && command.args.execId === session.execId), "ready session receives its current dimensions");
  assert.equal(await app.page.evaluate(`document.querySelector('${pane} [role=alert]')?.textContent ?? ''`), "");
  await clickButton(app.page, pane, "Stop");
  await until(async () => (await app.client.command("list_terminal_sessions")).length === 0, "PTY reaped");
}));

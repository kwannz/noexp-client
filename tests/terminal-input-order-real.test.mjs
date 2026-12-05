// 职责：在真实网络首个写入被延迟时验证终端键盘字符仍严格保序。
// 边界与依赖：CDP 仅延迟真实 HTTP 请求；后端、PTY 和 shell 均实际执行。
// 核心不变量：收到前一次写入确认前不发送后续字符，文件结果逐字节等于输入。
import assert from "node:assert/strict";
import test from "node:test";
import { readFile } from "node:fs/promises";
import path from "node:path";
import { clickButton, holdCommand } from "./helpers/chromium.mjs";
import { withApp, navigate, typeText, clickElement, until } from "../bench/app-eval/fixture.mjs";
import { openTerminal, typeTerminalKeys } from "../bench/app-eval/terminal.mjs";
import { makeWorkspace, bindWorkspace } from "../bench/lib/tools.mjs";

const pane = "[data-testid=interactive-terminal]";
for (const stopBeforeAck of [false, true]) test(`APP-QA-PTY-ORDER-01 ${stopBeforeAck ? "a failed write blocks queued bytes" : "real typed bytes stay ordered when the first HTTP write is delayed"}`, { timeout: 60000 }, () => withApp("terminal-input-order", async (app) => {
  const root = makeWorkspace(app.tmpRoot, "ordered-workspace", { "notes.txt": "PTY ordering\n" });
  const chat = await app.client.command("create_conversation", { title: "Ordered terminal input" });
  await bindWorkspace(app, chat.id, root, "collaborate");
  await navigate(app);
  await openTerminal(app, chat);
  await typeText(app.page, `${pane} input`, "stty -echo; printf 'READY-ORDER\\n'; while IFS= read -r line; do printf '%s\\n' \"$line\" >> typed.txt; done");
  await clickElement(app.page, `${pane} form button[type=submit]`);
  await until(async () => (await app.client.command("list_pending_asks")).length > 0, "real terminal approval");
  await clickButton(app.page, "body", "Approve once");
  const session = await until(async () => (await app.client.command("list_terminal_sessions"))[0], "real PTY starts");
  await until(() => app.client.events.some((event) => event.event === "terminal:stream_chunk" && event.payload.execId === session.execId && event.payload.chunk.includes("READY-ORDER")), "shell ready");
  const writes = [];
  app.page.on("Network.requestWillBeSent", ({ request }) => {
    if (request.url.endsWith("/api/command") && request.postData) {
      const command = JSON.parse(request.postData);
      if (command.cmd === "write_terminal") writes.push(command.args.input);
    }
  });
  const held = await holdCommand(app.page, "write_terminal");
  try {
    await typeTerminalKeys(app, "size");
    await held.sent();
    await app.page.evaluate("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))");
    assert.deepEqual(writes, ["s"], "later bytes wait for the first write acknowledgement");
    if (stopBeforeAck) {
      await clickButton(app.page, pane, "Stop");
      await until(async () => (await app.client.command("list_terminal_sessions")).length === 0, "Stop preempts queued input");
    }
  } finally { await held.release(); }
  if (stopBeforeAck) {
    await until(() => app.page.evaluate(`document.querySelector('${pane} [role=alert]')?.textContent.includes('no longer running')`), "actual write failure is visible");
    assert.deepEqual(writes, ["s"], "failed input does not deliver the remaining command suffix");
    await assert.rejects(readFile(path.join(session.cwd, "typed.txt"), "utf8"), { code: "ENOENT" });
    return;
  }
  const output = await until(async () => {
    try { return await readFile(path.join(session.cwd, "typed.txt"), "utf8"); }
    catch (error) { if (error.code === "ENOENT") return false; throw error; }
  }, "shell receives a complete line");
  assert.equal(output, "size\n");
  await clickButton(app.page, pane, "Stop");
  await until(async () => (await app.client.command("list_terminal_sessions")).length === 0, "PTY reaped");
}));

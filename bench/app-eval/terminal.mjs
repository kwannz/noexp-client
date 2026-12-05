// 职责：真实键盘驱动 PTY，核验尺寸、单次回显、审批脱离与 Stop/Kill。
// 边界与依赖：真实服务、shell、Git 和生产 xterm；不替代本地执行路径。
// 核心不变量：每个会话确实启动；输出与尺寸取自内核；后台保留必须经过审批。
import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { clickButton, selectHistoryItem } from "../../tests/helpers/chromium.mjs";
import { makeWorkspace, bindWorkspace } from "../lib/tools.mjs";
import { withApp, navigate, clickElement, typeText, pressKey, until, screenshot, output as outputDir } from "./fixture.mjs";

const pane = "[data-testid=interactive-terminal]";
export async function openTerminal(app, chat) {
  await selectHistoryItem(app.page, chat.title);
  await clickElement(app.page, 'header button[aria-label="Toggle right workspace"]');
  await clickButton(app.page, ".workspace-tool-tabs", "Terminal");
  await clickButton(app.page, "body", "Interactive");
  await until(() => app.page.evaluate(`!!document.querySelector('${pane} input')`), "interactive form");
}

async function approve(app, ruleId) {
  const ask = await until(async () => (await app.client.command("list_pending_asks")).find((item) => !ruleId || item.ruleId === ruleId), "terminal approval");
  await clickButton(app.page, "body", "Approve once");
  await until(async () => !(await app.client.command("list_pending_asks")).some((item) => item.requestId === ask.requestId), "approval resolved through UI");
}

export async function typeTerminalKeys(app, text) {
  await app.page.call("Emulation.setFocusEmulationEnabled", { enabled: true });
  await app.page.evaluate(`(() => {
    window.terminalInputEvents ??= [];
    if (!window.terminalInputObserved) {
      window.terminalInputObserved = true;
      for (const kind of ['keydown','keypress','keyup','input','focusin','focusout']) window.addEventListener(kind, e => window.terminalInputEvents.push({kind,key:e.key,keyCode:e.keyCode,data:e.data,tag:e.target.tagName,classes:e.target.className}), true);
    }
    document.querySelector('${pane} .xterm-helper-textarea').focus();
  })()`);
  for (const key of [...text, "Enter"]) {
    const letter = /^[a-z]$/i.test(key), digit = /^\d$/.test(key);
    const code = letter ? `Key${key.toUpperCase()}` : digit ? `Digit${key}` : key === "-" ? "Minus" : key;
    const windowsVirtualKeyCode = key === "Enter" ? 13 : key === "-" ? 189 : key.toUpperCase().charCodeAt(0);
    await app.page.call("Input.dispatchKeyEvent", { type: "keyDown", key, code, windowsVirtualKeyCode, text: key === "Enter" ? "\r" : key });
    await app.page.call("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode });
  }
}

export async function exercisePty(app, chat, rounds = 10, afterRound = () => {}) {
  const commands = [];
  app.page.on("Network.requestWillBeSent", ({ request }) => {
    if (request.url.endsWith("/api/command") && request.postData) {
      const command = JSON.parse(request.postData);
      if (["write_terminal", "resize_terminal"].includes(command.cmd)) commands.push(command);
    }
  });
  await openTerminal(app, chat);
  const observations = [];
  for (let i = 0; i < rounds; i++) {
    await until(() => app.page.evaluate(`!document.querySelector('${pane} input').readOnly`), "previous terminal run completed");
    const name = `pty-${i}`;
    await app.page.evaluate(`document.querySelector('${pane} input').select()`);
    await typeText(app.page, `${pane} input`, `stty -echo; echo $$ > ${name}.pid; printf 'READY-${i}\\n'; while IFS= read -r line; do case "$line" in size) stty size > ${name}.size;; *) printf 'ECHO:%s\\n' "$line";; esac; done`);
    await clickElement(app.page, `${pane} form button[type=submit]`);
    await approve(app);
    const session = await until(async () => (await app.client.command("list_terminal_sessions")).find((entry) => entry.conversationId === chat.id), "real PTY alive");
    await until(() => app.client.events.some((event) => event.event === "terminal:stream_chunk" && event.payload.execId === session.execId && event.payload.chunk.includes(`READY-${i}`)), "ready output");
    await until(() => app.page.evaluate(`[...document.querySelectorAll('${pane} button')].some(b => b.textContent.trim() === 'Stop') && !!document.querySelector('${pane} .xterm-helper-textarea')`), "terminal UI is accepting input");
    await typeTerminalKeys(app, `hello-${i}`);
    const output = () => app.client.events.filter((event) => event.event === "terminal:stream_chunk" && event.payload.execId === session.execId).map((event) => event.payload.chunk).join("");
    try { await until(() => output().includes(`ECHO:hello-${i}`), "actual keyboard input echoes"); }
    catch (error) {
      await writeFile(path.join(outputDir, "terminal-input-diagnostic.json"), JSON.stringify({ output: output(), commands, asks: await app.client.command("list_pending_asks"), focus: await app.page.evaluate("({tag:document.activeElement?.tagName,classes:document.activeElement?.className,value:document.activeElement?.value,events:window.terminalInputEvents})") }, null, 2));
      throw error;
    }
    assert.equal(output().split(`ECHO:hello-${i}`).length - 1, 1, "single echo only");
    await until(() => app.page.evaluate(`!!document.querySelector('${pane} select option[value="${session.execId}"]')`), "live session controls are mounted before measuring resize");
    await app.page.evaluate("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))");
    const beforeResize = (await app.client.command("list_terminal_sessions")).find((item) => item.execId === session.execId);
    await app.page.call("Emulation.setDeviceMetricsOverride", { width: i % 2 ? 1440 : 1200, height: i % 2 ? 900 : 800, deviceScaleFactor: 1, mobile: false });
    // CDP viewport acknowledgement precedes layout and xterm's next-frame fit.
    await app.page.evaluate("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve(true))))");
    const resized = await until(async () => {
      const current = (await app.client.command("list_terminal_sessions")).find((item) => item.execId === session.execId);
      const paintedRows = await app.page.evaluate(`document.querySelector('${pane} .xterm-rows')?.children.length`);
      return current && current.size.rows === paintedRows && (current.size.cols !== beforeResize.size.cols || current.size.rows !== beforeResize.size.rows) && current;
    }, "browser resize reaches portable-pty");
    await typeTerminalKeys(app, "size");
    const actual = await until(async () => {
      try { return (await readFile(path.join(session.cwd, `${name}.size`), "utf8")).trim(); }
      catch (error) { if (error.code === "ENOENT") return false; throw error; }
    }, "real stty result");
    assert.deepEqual(actual.split(/\s+/).map(Number), [resized.size.rows, resized.size.cols]);
    if (i === 0) {
      await clickButton(app.page, pane, "Keep in background");
      await approve(app, "fixed.terminal_detach");
      assert.equal((await app.client.command("list_terminal_sessions"))[0].detached, true);
      await screenshot(app.page, "pty-approved-background");
      await clickElement(app.page, 'header button[aria-label="Toggle right workspace"]');
      assert.equal((await app.client.command("list_terminal_sessions")).length, 1, "explicitly detached run survives closing panel");
      await clickElement(app.page, 'header button[aria-label="Toggle right workspace"]');
      if (!await app.page.evaluate(`!!document.querySelector('${pane}')`)) await clickButton(app.page, "body", "Interactive");
      await until(() => app.page.evaluate(`!!document.querySelector('${pane} select')`), "background session chooser");
      await app.page.evaluate(`(() => { const e=document.querySelector('${pane} select'); e.value=${JSON.stringify(session.execId)}; e.dispatchEvent(new Event('change',{bubbles:true})); })()`);
    }
    await clickButton(app.page, pane, i % 2 ? "Kill processes" : "Stop");
    await until(async () => (await app.client.command("list_terminal_sessions")).length === 0, "Stop/Kill reaps PTY");
    const pid = Number((await readFile(path.join(session.cwd, `${name}.pid`), "utf8")).trim());
    await until(() => { try { process.kill(pid, 0); return false; } catch (error) { if (error.code === "ESRCH") return true; throw error; } }, "PTY process exited");
    observations.push({ execId: session.execId, size: resized.size, stty: actual, echoCount: 1, detached: i === 0, action: i % 2 ? "kill" : "stop", pidExited: true });
    await afterRound(observations.at(-1));
  }
  await screenshot(app.page, "pty-after-ten-clean-stops");
  return observations;
}

export async function terminalInteraction(rounds = 10) {
  return withApp("terminal", async (app) => {
    const root = makeWorkspace(app.tmpRoot, "pty-workspace", { "notes.txt": "PTY acceptance\n" });
    const chat = await app.client.command("create_conversation", { title: "Interactive PTY acceptance" });
    await bindWorkspace(app, chat.id, root, "collaborate");
    await navigate(app);
    return { rounds: await exercisePty(app, chat, rounds) };
  });
}

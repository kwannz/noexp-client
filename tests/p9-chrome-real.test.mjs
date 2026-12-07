/**
 * 职责：在真实应用中验收 50px 图标栏、设置模态框、全页管理与真实通知。
 * 边界与依赖：隔离 Chromium、真实 server/SQLite/pi 与环回模型协议端点。
 * 核心不变量：页面导航可前进后退，三语控件可用，统计只显示实际来源数据。
 */
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickElement, interceptFetch, pressKey, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { cleanupResources, deferCleanup } from "./helpers/cleanup.mjs";

test("[P9-CHROME] real trilingual shell has rail, centered settings, entity routes and measured notifications", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("No isolated Chromium available");
  const dir = await mkdtemp(path.join(os.tmpdir(), "noexp-p9-chrome-"));
  deferCleanup(t, () => rm(dir, { recursive: true, force: true }));
  const gateway = await createGateway();
  let server, client, browser;
  deferCleanup(t, async () => { await browser?.stop(); client?.close(); await server?.stop(); await gateway.close(); });
  server = await startServer({ binary: serverBinary().path, distDir: await ensureTestDistDir(path.join(dir, "dist")), dataDir: path.join(dir, "data"), gatewayPort: gateway.port });
  client = await connect(server, gateway.baseUrl);
  const chat = await client.command("create_conversation", { title: "Chrome acceptance", activeModel: BENCH_MODEL });
  await client.command("bind_workspace", { conversationId: chat.id, workspaceRoot: makeWorkspace(dir, "repo", { "input.txt": "real workspace" }) });
  browser = await startTestChromium(executable, path.join(dir, "chromium"));
  const page = await browser.open("about:blank");
  await page.call("Runtime.enable"); await page.call("Page.enable");
  await page.call("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  const { identifier } = await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
  await page.call("Page.navigate", { url: server.baseUrl });
  const js = (source) => page.evaluate(source);
  const errors = [];
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
  await selectHistoryItem(page, "Chrome acceptance");
  await page.call("Page.removeScriptToEvaluateOnNewDocument", { identifier });
  await clickElement(page, 'button[aria-label="Hide sidebar (⌘B)"]');
  await until(() => js('document.querySelector("[data-testid=sidebar-rail]")?.getBoundingClientRect().width === 50'), "collapsed rail is 50px");
  await clickElement(page, '[data-testid=sidebar-rail] [data-tool-entry=settings]');
  await until(() => js('!!document.querySelector("[data-testid=settings-modal]")'), "centered settings");
  await until(() => js('(() => { const r = document.querySelector("[data-testid=settings-modal]")?.getBoundingClientRect(); return r && Math.abs(r.y + r.height / 2 - innerHeight / 2) < 2; })()'), "settings transition settles at center");
  const bounds = await js('(() => { const r = document.querySelector("[data-testid=settings-modal]").getBoundingClientRect(); return {x:r.x,y:r.y,w:r.width,h:r.height,vw:innerWidth,vh:innerHeight}; })()');
  assert.ok(Math.abs(bounds.x + bounds.w / 2 - bounds.vw / 2) < 2, JSON.stringify(bounds));
  assert.ok(Math.abs(bounds.y + bounds.h / 2 - bounds.vh / 2) < 2, JSON.stringify(bounds));
  const beforeConfig = await client.command("get_config");
  await clickElement(page, '[data-testid=settings-modal] [data-testid=settings-nav-instructions]');
  await until(() => js('!!document.querySelector("[data-testid=settings-modal] textarea")'), "instructions editor is shown");
  await js('document.querySelector("[data-testid=settings-modal] textarea").focus()');
  await page.call("Input.insertText", { text: "unsaved acceptance instructions" });
  await pressKey(page, "Escape", "Escape");
  await until(() => js('!!document.querySelector("[data-testid=settings-modal] [role=alert]")'), "unsaved settings close is guarded");
  await clickElement(page, '[data-testid=settings-modal] [role=alert] button:nth-child(2)');
  await until(() => js('!document.querySelector("[data-testid=settings-modal]")'), "settings closed after discard");
  assert.equal((await client.command("get_config")).globalUserRules, beforeConfig.globalUserRules);
  for (const [id, route] of [["roles", "/apps"], ["plugins", "/integrations"], ["skills", "/skills"]]) {
    await clickElement(page, `[data-testid=sidebar-rail] [data-tool-entry=${id}]`);
    await until(() => js(`location.pathname === ${JSON.stringify(route)} && !!document.querySelector('[data-testid=entity-view]')`), `full page ${route}`);
    assert.equal(await js('!!document.querySelector("[role=dialog][aria-modal=true]")'), false);
  }
  await clickElement(page, '[data-testid=sidebar-rail] [data-tool-entry=settings]');
  await until(() => js('!!document.querySelector("[data-testid=settings-modal]")'), "settings over the entity page");
  assert.equal(await js("location.pathname"), "/skills", "opening settings keeps the underlying route");
  await clickElement(page, '[data-testid=settings-modal] [data-testid=settings-nav-instructions]');
  await until(() => js('!!document.querySelector("[data-testid=settings-modal] textarea")'), "instructions editor is shown again");
  await js('document.querySelector("[data-testid=settings-modal] textarea").focus()');
  await page.call("Input.insertText", { text: "history-safe draft" });
  for (const [action, route] of [["back", "/integrations"], ["forward", "/skills"]]) {
    await js(`history.${action}()`);
    await until(() => js(`location.pathname === ${JSON.stringify(route)}`), `history ${action} changes the underlying page`);
    assert.ok(await js('document.querySelector("[data-testid=settings-modal] textarea")?.value.includes("history-safe draft")'), "history navigation preserves the open draft");
  }
  await pressKey(page, "Escape", "Escape");
  await until(() => js('!!document.querySelector("[data-testid=settings-modal] [role=alert]")'), "history draft still requires discard confirmation");
  await clickElement(page, '[data-testid=settings-modal] [role=alert] button:nth-child(2)');
  await until(() => js('!document.querySelector("[data-testid=settings-modal]")'), "history draft explicitly discarded");
  assert.equal(await js("location.pathname"), "/skills");
  await js("history.back()");
  await until(() => js('location.pathname === "/integrations"'), "back restores integrations");
  await clickElement(page, '[data-testid=entity-view] [data-testid=entity-back]');
  await until(() => js('location.pathname === "/"'), "back to chat");
  await clickElement(page, '[data-testid=notifications-trigger]');
  await until(() => js('!!document.querySelector("[data-testid=notifications-popover]")'), "notifications open");
  await until(() => js('document.querySelector("[data-testid=notifications-popover]").textContent.includes("No scheduled runs")'), "real empty schedule state");
  assert.ok(await js('document.querySelector("[data-testid=notifications-popover]").textContent.includes("Not reported")'));
  await pressKey(page, "Escape", "Escape");
  gateway.on("p9-notification", { chunks: ["Measured response."], usage: { input_tokens: 17, output_tokens: 3, total_tokens: 20 } });
  const job = await client.command("save_schedule_job", { job: { id: "", name: "Notification acceptance", prompt: "[[p9-notification]] report", skillId: null, roleId: null, conversationId: chat.id, model: BENCH_MODEL, trigger: { kind: "interval", secs: 3600 }, enabled: false, tags: [], runCount: 0, updatedAt: "" } });
  const outcome = await client.command("run_schedule_job_now", { jobId: job.id });
  assert.equal(outcome.status, "completed");
  await clickElement(page, '[data-testid=notifications-trigger]');
  await until(() => js(`!!document.querySelector('[data-schedule-run="${outcome.id}"]')`), "actual scheduled outcome appears");
  await until(() => js('document.querySelector("[data-testid=notification-input-tokens]")?.textContent === "17"'), "input tokens match gateway report");
  assert.equal(await js('document.querySelector("[data-testid=notification-output-tokens]").textContent'), "3");
  await pressKey(page, "Escape", "Escape");

  await client.command("set_conversation_permission", { conversationId: chat.id, mode: "collaborate" });
  const terminal = client.commandRaw("execute_terminal_command", { req: { conversationId: chat.id, command: `touch ${path.join(dir, "must-not-be-created.txt")}`, cwd: null, execId: "notification-ask", timeoutSecs: 30 } });
  const pending = await until(async () => (await client.command("list_pending_asks"))[0], "real terminal waits for approval");
  await clickElement(page, '[data-testid=notifications-trigger]');
  await until(() => js(`!!document.querySelector('[data-notification-ask="${pending.requestId}"]')`), "live request appears in bell");
  await clickElement(page, `[data-notification-ask="${pending.requestId}"]`);
  await client.command("resolve_ask", { requestId: pending.requestId, approved: false, note: null, decision: { decision: "deny" } });
  assert.ok((await terminal).status >= 400, "denied command is not executed");

  // Missing scheduled-run data remains an error, rather than becoming an empty success.
  const interception = await interceptFetch(page, [{ urlPattern: "*/api/command", requestStage: "Request" }], ({ requestId, request }) => {
    const name = request.postData ? JSON.parse(request.postData).cmd : null;
    return page.call(name === "list_schedule_runs" ? "Fetch.failRequest" : "Fetch.continueRequest", name === "list_schedule_runs" ? { requestId, errorReason: "ConnectionRefused" } : { requestId });
  });
  let readError;
  try {
    await clickElement(page, '[data-testid=notifications-trigger]');
    await until(() => js('document.querySelector("[data-testid=notifications-popover] [role=alert]")?.textContent.includes("Could not load scheduled runs")'), "notification read error is visible");
  } catch (error) {
    readError = error;
  }
  await cleanupResources([() => interception.stop()], readError);
  await pressKey(page, "Escape", "Escape");

  for (const [locale, settings, metrics] of [["zh-CN", "设置", "模型用量 · 当前对话"], ["zh-TW", "設定", "模型用量 · 目前對話"]]) {
    await js(`localStorage.setItem("noexp-locale", ${JSON.stringify(locale)})`);
    await page.call("Page.navigate", { url: `${server.baseUrl}/apps` });
    await until(() => js('!!document.querySelector("[data-testid=entity-view]")'), "direct entity URL restores a page");
    await until(() => js('document.querySelector("[data-testid=sidebar-rail]")?.getBoundingClientRect().width === 50'), "rail remains 50px after reload");
    await clickElement(page, '[data-testid=sidebar-rail] [data-tool-entry=settings]');
    await until(() => js(`document.querySelector('[data-testid=settings-modal] h2')?.textContent === ${JSON.stringify(settings)}`), "translated settings title");
    await pressKey(page, "Escape", "Escape");
    await until(() => js('!document.querySelector("[data-testid=settings-modal]")'), "translated settings closes");
    await clickElement(page, '[data-testid=notifications-trigger]');
    await until(() => js(`document.querySelector('[data-testid=notifications-popover]')?.textContent.includes(${JSON.stringify(metrics)})`), "translated notifications");
    await pressKey(page, "Escape", "Escape");
  }
  assert.deepEqual(errors, []);
});

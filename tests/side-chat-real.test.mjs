// 职责：在真实双聊天页面验证独立草稿、回合、故障恢复与侧聊回传。
// 边界与依赖：实际服务、SQLite、pi、生产前端和隔离 Chromium。
// 核心不变量：故障注入等待真实数据库写锁，不修改产品行为或跳过界面断言。
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { DatabaseSync } from "node:sqlite";
import { setTimeout as delay } from "node:timers/promises";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, historyItemPoint, pressKey, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";


// The sandbox has an opaque origin. Read its rendered document through the real frame's CDP target.
async function previewBody(page) {
  const { root } = await page.call("DOM.getDocument");
  const { nodeId } = await page.call("DOM.querySelector", { nodeId: root.nodeId, selector: 'iframe[src$="/__preview_sandbox"]' });
  if (!nodeId) return null;
  const { node: { frameId } } = await page.call("DOM.describeNode", { nodeId });
  const params = { expression: "document.body?.innerText", returnByValue: true };
  const { targetInfos } = await page.call("Target.getTargets");
  if (!targetInfos.some((target) => target.targetId === frameId)) {
    const { executionContextId } = await page.call("Page.createIsolatedWorld", { frameId });
    return (await page.call("Runtime.evaluate", { ...params, contextId: executionContextId })).result.value;
  }
  const { sessionId } = await page.call("Target.attachToTarget", { targetId: frameId, flatten: false });
  const reply = Promise.withResolvers();
  const stop = page.on("Target.receivedMessageFromTarget", (event) => {
    if (event.sessionId !== sessionId) return;
    const response = JSON.parse(event.message);
    if (response.id === 1) reply.resolve(response);
  });
  try {
    await page.call("Target.sendMessageToTarget", { sessionId, message: JSON.stringify({ id: 1, method: "Runtime.evaluate", params }) });
    const response = await Promise.race([reply.promise, delay(1500, null, { ref: false })]);
    assert.ok(response && !response.error, "The preview sandbox must answer the CDP body query");
    return response.result.result.value;
  } finally {
    stop();
    await page.call("Target.detachFromTarget", { sessionId });
  }
}

test("[SIDE-01] two chat panes keep their drafts and runs, queue an explicit return, and restore a persisted side chat", async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-side-chat-"));
  const gateway = await createGateway();
  let server, client, browser;
  let bodyError;
  try {
    const binary = serverBinary().path;
    const distDir = await ensureTestDistDir(path.join(dir, "dist"));
    const documents = path.join(dir, "documents");
    await mkdir(documents);
    const start = async () => {
      server = await startServer({ binary, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port,
        extraEnv: { NOEXP_WORKSPACE_DOCUMENTS_DIR: documents } });
      client = await connect(server, gateway.baseUrl);
    };
    await start();
    const parent = await client.command("create_conversation", { title: "Side acceptance", activeModel: BENCH_MODEL });
    await client.command("set_conversation_permission", { conversationId: parent.id, mode: "plan" });
    gateway.on("side-fail", { status: 400, jsonBody: { error: { message: "Side validation failed", code: "invalid_request_error" } } });
    gateway.on("side-main", { chunks: ["Parent starting", " ", "Parent finished"], chunkDelayMs: 6500 });
    gateway.on("side-artifact", { chunks: [
      "```html\n<!doctype html><html><body><h1>Side preview</h1><script>throw new Error('Scoped preview failure')</script></body></html>\n```",
    ] });
    gateway.on("side-result", { chunks: ["Selected side result."] });
    // The app ships no skills (SEED-SKILLS-DEL-01); the user saves the one this flow names.
    const installedSkill = await client.command("save_skill", { skill: {
      id: "", title: "Side acceptance skill", subtitle: "", icon: "", systemPrompt: "Answer briefly.",
      enabledTools: [], defaultModel: BENCH_MODEL, category: "general", tags: [], version: "",
      recommendedRole: null, allowedTools: [], checklist: [], usageCount: 0, updatedAt: "",
    } });
    assert.ok(installedSkill.id);
    const quotedPartial = `Side partial @builder @skill:${installedSkill.id} stays literal`;
    gateway.on("side-stop", { chunks: [quotedPartial, " should stop"], stallAfter: 1 });
    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    const wide = "main", side = 'section[aria-label="Side chat"]';
    const click = (scope, label) => clickButton(page, scope, label);
    const key = (value, code, modifiers = 0) => pressKey(page, value, code, modifiers);
    const historyPoint = (title) => historyItemPoint(page, title);
    const selectHistory = (title) => selectHistoryItem(page, title);
    const report = async (description) => {
      await until(() => page.evaluate('document.querySelector("#feedback-desc-input")?.checkVisibility()'), "A report form must open");
      await page.evaluate('document.querySelector("#feedback-desc-input").focus(); document.querySelector("#feedback-desc-input").select()');
      await page.call("Input.insertText", { text: description });
      await click("body", "Submit feedback");
      const saved = await until(async () => (await client.command("list_feedback", { limit: 20 })).find((item) => item.description === description),
        "The feedback should be persisted in the real local database");
      await key("Escape", "Escape");
      return saved;
    };
    const textIn = (scope) => page.evaluate(`document.querySelector(${JSON.stringify(scope + " textarea")})?.value`);
    const fill = async (scope, content) => {
      await until(() => page.evaluate(`(() => {
        const input = document.querySelector(${JSON.stringify(scope + " textarea")});
        if (!input?.checkVisibility()) return false; input.focus(); input.select(); return true;
      })()`), "The target composer must be visible");
      await page.call("Input.insertText", { text: content });
      assert.equal(await textIn(scope), content);
    };
    const navigate = () => page.call("Page.navigate", { url: server.baseUrl });
    const ready = () => until(() => page.evaluate('[...document.querySelectorAll("main button")].some((b) => b.textContent.trim() === "Open a side chat" && !b.disabled)'), "The selected parent should load");
    let initialTreeRequest, failedTreeStatus;
    const stopIntercepting = page.on("Fetch.requestPaused", ({ requestId, request, responseStatusCode }) => {
      const cmd = request.postData && JSON.parse(request.postData);
      const parentTree = cmd?.cmd === "get_conversation_tree" && cmd.args.conversationId === parent.id;
      if (responseStatusCode === undefined && parentTree && !initialTreeRequest) {
        initialTreeRequest = requestId;
        return;
      }
      if (parentTree && responseStatusCode >= 400) failedTreeStatus = responseStatusCode;
      void page.call(responseStatusCode === undefined ? "Fetch.continueRequest" : "Fetch.continueResponse", { requestId });
    });
    await page.call("Fetch.enable", { patterns: ["Request", "Response"].map((requestStage) => ({ urlPattern: "*/api/command", requestStage })) });
    await navigate();
    await until(() => initialTreeRequest, "The actual initial parent tree request should be in flight");
    assert.equal(await page.evaluate("!!document.querySelector('main textarea')"), false, "Typing must wait until the draft has a conversation owner");
    assert.match(await page.evaluate('document.querySelector("main [role=status]").textContent'), /Loading/);
    const database = new DatabaseSync(server.dbPath);
    database.exec("PRAGMA busy_timeout = 5000");
    try {
      database.exec("ALTER TABLE message_nodes RENAME TO interrupted_side_test_nodes");
      await page.call("Fetch.continueRequest", { requestId: initialTreeRequest });
      await until(() => page.evaluate('!!document.querySelector("main [role=alert] button")'), "The real tree storage failure must expose a retry");
      assert.equal(failedTreeStatus, 500);
      assert.equal(await page.evaluate("!!document.querySelector('main textarea')"), false);
      database.exec("ALTER TABLE interrupted_side_test_nodes RENAME TO message_nodes");
    } finally {
      database.close();
    }
    await click("main [role=alert]", "Retry");
    await ready();
    stopIntercepting();
    await page.call("Fetch.disable");
    await fill(wide, "Parent draft");
    await click(wide, "Open a side chat");
    await fill(side, "Side draft");
    const tools = '[data-workspace-region="tools"]';
    const switcher = '[data-testid="narrow-pane-switcher"]';
    await t.test("wide tools and the selected side composer can be used at the same time", async () => {
      const stack = await page.evaluate(`(() => {
        const tool = document.querySelector(${JSON.stringify(tools)});
        const child = document.querySelector(${JSON.stringify(side)});
        if (!tool?.checkVisibility() || !child?.checkVisibility()) return null;
        const a = tool.getBoundingClientRect(), b = child.getBoundingClientRect();
        return { above: a.bottom <= b.top + 1, aligned: Math.abs(a.x - b.x) < 2, fits: a.height > 100 && b.height > 160 };
      })()`);
      assert.deepEqual(stack, { above: true, aligned: true, fits: true });
      await click(tools, "Terminal");
      assert.equal(await textIn(side), "Side draft");
    });
    const list = () => client.command("list_conversations", { query: null });
    const child = (await list()).find((c) => c.parentConversationId === parent.id);
    assert.ok(child);
    assert.equal(child.forkMessageId, null);
    assert.equal(await page.evaluate(`document.querySelector(${JSON.stringify(side + " select")}).selectedOptions[0].text`), "Side acceptance · Side chat");

    const permission = (scope) => page.evaluate(`(() => { const pill = document.querySelector(${JSON.stringify(scope)}).querySelector('[data-testid="permission-mode-pill"]'); return [pill.dataset.permissionMode, pill.disabled]; })()`);
    assert.deepEqual(await permission(wide), ["plan", false]);
    assert.deepEqual(await permission(side), ["plan", true]);
    await page.call("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 1, mobile: false });
    await t.test("narrow main, tools and side select independently and keep the drafts", async () => {
      await click(switcher, "Tools");
      await click(tools, "Terminal");
      assert.equal(await page.evaluate(`document.querySelector(${JSON.stringify(side + " textarea")})?.checkVisibility() ?? false`), false);
      await click(switcher, "Main task");
      assert.equal(await textIn(wide), "Parent draft");
      await click(switcher, "Side chat");
      assert.equal(await textIn(side), "Side draft");
    });
    assert.equal(await textIn(side), "Side draft");
    await click(side, "Close side chat");
    await t.test("closing a side chat at 390px moves keyboard focus to the main draft", async () => {
      await until(() => page.evaluate('document.activeElement === document.querySelector("main textarea")'), "Closing must restore keyboard focus to the visible main composer", 1000);
    });
    await click(wide, "Open a side chat");
    await t.test("opening a side chat at 390px puts keyboard input in the side draft", async () => {
      await until(() => page.evaluate(`document.activeElement === document.querySelector(${JSON.stringify(side + " textarea")})`), "Opening must focus the visible side composer", 1000);
      await page.call("Input.insertText", { text: " after reopen" });
      assert.equal(await textIn(side), "Side draft after reopen");
    });
    await until(async () => (await textIn(side))?.startsWith("Side draft"), "Opening at 390px must reveal the side composer directly");
    await click('[data-testid="narrow-pane-switcher"]', "Main task");
    assert.equal(await textIn(wide), "Parent draft");
    await t.test("switching the narrow pane to Main keeps a selection already made in the main draft", async () => {
      await click(switcher, "Side chat");
      await until(() => page.evaluate(`document.querySelector(${JSON.stringify(side + " textarea")})?.checkVisibility()`), "The side composer must be shown");
      // One script task: no frame can run between the switch and the selection, so the composer's
      // own focus frame always comes after the user's selection.
      const selection = await page.evaluate(`(async () => {
        [...document.querySelectorAll(${JSON.stringify(switcher + " button")})].find((b) => b.textContent.trim() === "Main task").click();
        for (let i = 0; i < 5; i++) await null;
        const input = document.querySelector("main textarea");
        if (!input?.checkVisibility()) return "the main composer is not shown right after the switch";
        input.focus(); input.setSelectionRange(0, 6);
        await new Promise(requestAnimationFrame); await new Promise(requestAnimationFrame);
        return [document.activeElement === input, input.selectionStart, input.selectionEnd];
      })()`);
      assert.deepEqual(selection, [true, 0, 6], "The composer must not collapse a selection the user already made in it");
      assert.equal(await textIn(wide), "Parent draft");
    });
    await t.test("closing Settings on the narrow main pane restores input to the main draft", async () => {
      await fill(wide, "Parent draft");
      await key(",", "Comma", 2);
      await until(() => page.evaluate('document.querySelector(\'[role="dialog"][aria-label="Settings"]\')?.contains(document.activeElement)'), "Keyboard focus must enter the settings drawer");
      await key("Escape", "Escape");
      await until(() => page.evaluate('document.activeElement === document.querySelector("main textarea")'), "Dismissing settings must return focus to the visible main composer");
      await page.call("Input.insertText", { text: " after settings" });
      assert.equal(await textIn(wide), "Parent draft after settings");
    });
    await click(wide, "Open a side chat");
    await until(async () => (await textIn(side))?.startsWith("Side draft"), "Reopening the side must preserve its draft after main-pane settings");
    assert.equal(await page.evaluate("document.documentElement.scrollWidth <= innerWidth"), true);
    await page.call("Emulation.clearDeviceMetricsOverride");
    await until(() => page.evaluate('[...document.querySelectorAll("textarea")].filter((el) => el.checkVisibility()).length === 2'), "Both panes should mount in the wide layout");
    let parentSendReceipt, parentEnqueueStatus;
    const stopHoldingParent = page.on("Fetch.requestPaused", ({ requestId, request, responseStatusCode }) => {
      const command = request.postData && JSON.parse(request.postData);
      if (!parentSendReceipt && command?.cmd === "send_message" && command.args.req.conversationId === parent.id) {
        parentSendReceipt = requestId;
        return;
      }
      // The server answers enqueue_message only after the queue row is committed, so its response is the real completion signal.
      if (command?.cmd === "enqueue_message" && command.args.conversationId === parent.id) parentEnqueueStatus = responseStatusCode;
      void page.call("Fetch.continueResponse", { requestId });
    });
    await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Response" }] });
    await fill(wide, "[[side-main]]");
    await click(wide, "Send message");
    await until(() => gateway.byTag("side-main").some((r) => r.chunksWritten), "Parent stream should start");
    await fill(side, "[[side-result]]");
    await click(side, "Send message");
    await until(() => page.evaluate(`document.querySelector(${JSON.stringify(side)})?.textContent.includes("Selected side result.")`), "Side response should arrive alongside the parent run");
    const tree = (id) => client.command("get_conversation_tree", { conversationId: id });
    assert.deepEqual((await tree(parent.id)).activePath.filter((m) => m.role === "user").map((m) => m.content), ["[[side-main]]"]);
    await t.test("an explicit side return enters its parent's queue before the original send acknowledgement arrives", async () => {
      await until(() => parentSendReceipt, "Hold the genuine response to the main send");
      try {
        await click(side, "Send to main chat");
        await until(() => parentEnqueueStatus, "Send to main chat must enqueue into the parent while its send acknowledgement is held");
        assert.equal(parentEnqueueStatus, 200);
        assert.ok((await client.command("list_queued_messages", { conversationId: parent.id })).items.some((item) => item.content === "Selected side result."),
          "The side result must be in the parent's durable queue before its send acknowledgement");
      } finally {
        await page.call("Fetch.continueResponse", { requestId: parentSendReceipt });
        stopHoldingParent();
        await page.call("Fetch.disable");
      }
    });
    await fill(side, "[[side-stop]]");
    await click(side, "Send message");
    await until(() => gateway.byTag("side-stop").some((r) => r.chunksWritten), "Side reply should stream before Stop");
    await click(side, "Close side chat");
    await click(wide, "Open a side chat");
    await until(() => page.evaluate(`document.querySelector(${JSON.stringify(side)})?.textContent.includes("Side partial")`), "Reopening a live side run should keep its streamed text");
    await click(side, "Stop response");
    assert.ok(await client.waitFor((e) => e.event === "run:phase" && e.payload.conversationId === child.id && e.payload.phase === "cancelled", 10000));
    assert.ok(await client.waitFor((e) => e.event === "run:done" && e.payload.conversationId === parent.id, 30000), "The parent must finish after stopping the side");
    await t.test("explicitly returned cancelled text is a literal quote and manual mentions still delegate", async () => {
      const cancelled = await client.waitFor((e) => e.event === "run:phase" && e.payload.conversationId === child.id && e.payload.phase === "cancelled", 3000);
      assert.ok(cancelled);
      assert.equal((await tree(child.id)).nodes[cancelled.payload.messageId].content, quotedPartial);
      const userMessages = async () => (await tree(parent.id)).activePath.filter((m) => m.role === "user");
      assert.equal((await userMessages()).filter((m) => m.content === quotedPartial).length, 0);
      const sends = [];
      await page.call("Network.enable");
      const listen = page.on("Network.requestWillBeSent", ({ request }) => {
        if (!request.url.endsWith("/api/command") || !request.postData) return;
        const command = JSON.parse(request.postData);
        if (command.cmd === "send_message" && command.args.req.conversationId === parent.id) sends.push(command.args.req);
      });
      try {
        await until(async () => (await client.command("list_queued_messages", { conversationId: parent.id })).items.length === 0,
          "The earlier explicit return must finish draining before testing the idle-parent path");
        await until(async () => !(await client.command("list_background_tasks")).some((task) => task.conversationId === parent.id &&
          ["queued", "running", "awaiting_approval"].includes(task.status)), "The explicitly returned text should take the normal idle-parent send path");
        // Backend completion precedes delivery of its terminal event to this browser.
        // This case asserts the idle-parent path, so observe the actual parent controls too.
        await until(() => page.evaluate(`(() => {
          const buttons = [...document.querySelectorAll(${JSON.stringify(wide + " button")})];
          return !buttons.some(b => b.getAttribute('aria-label') === 'Stop response') &&
            buttons.some(b => b.getAttribute('aria-label') === 'Send message');
        })()`), "The browser must show the idle parent before explicitly returning text");
        const row = side + ' article[data-message-id="' + cancelled.payload.messageId + '"]';
        await click(row, "Send to main chat");
        const returned = await until(() => sends.find((request) => request.content === quotedPartial), "The selected cancelled prefix should reach the parent as one real send");
        await until(async () => (await userMessages()).filter((m) => m.content === quotedPartial).length === 1, "Persist exactly the selected visible text in the parent");
        const manual = `Manual @builder @skill:${installedSkill.id} describe this local test`;
        await fill(wide, manual);
        await click(wide, "Send message");
        const composed = await until(() => sends.find((request) => request.content === manual), "Manual role syntax must still be submitted from the main composer");
        assert.deepEqual(composed.directDelegations.map((item) => item.roleId), ["builder"]);
        assert.deepEqual(composed.preloadSkills, [installedSkill.id]);
        assert.deepEqual(returned.directDelegations, [], "Quoting a role name cannot issue a delegated task");
        assert.deepEqual(returned.preloadSkills, []);
      } finally {
        listen();
      }
    });
    await fill(side, "[[side-fail]]");
    await click(side, "Send message");
    const failedSide = await client.waitFor((e) => e.event === "run:phase" && e.payload.conversationId === child.id && e.payload.phase === "failed", 12000);
    assert.ok(failedSide, "A real HTTP 400 should end the side run");
    await t.test("feedback from a side run error is linked to its own conversation", async () => {
      await click("body", "Report Issue");
      const saved = await report("The side request failed validation");
      assert.equal(saved.runId, failedSide.payload.runId);
      assert.equal(saved.conversationId, child.id);
    });
    await page.call("Network.enable");
    await page.call("Network.emulateNetworkConditions", { offline: true, latency: 0, downloadThroughput: 0, uploadThroughput: 0 });
    await click(side, "Close side chat");
    assert.equal(await page.evaluate(`!!document.querySelector(${JSON.stringify(side)})`), false);
    await page.call("Network.emulateNetworkConditions", { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
    await click(wide, "Open a side chat");
    await until(() => page.evaluate(`document.querySelector(${JSON.stringify(side)})?.textContent.includes("Selected side result.")`), "Reopening after reconnect restores the side history");
    client.close();
    await server.stop();
    await start();
    await navigate();
    await ready();
    await click(wide, "Open a side chat");
    await until(() => page.evaluate(`document.querySelector(${JSON.stringify(side)})?.textContent.includes("Selected side result.")`), "Persisted parent relationship should restore the same chat after server restart");
    assert.deepEqual((await list()).filter((c) => c.parentConversationId === parent.id).map((c) => c.id), [child.id]);
    await fill(wide, "Parent draft after restart");
    await click(side, "Skills");
    await click(side, "Skills Library");
    await click("body", "Apply");
    await until(async () => (await tree(child.id)).conversation.skillId, "The side's selected skill should be persisted");
    assert.equal((await tree(parent.id)).conversation.skillId, null, "Applying the skill must leave the parent selection intact");
    await fill(side, "[[side-artifact]]");
    await click(side, "Send message");
    await click(side, "Open Preview");
    await until(() => page.evaluate(`!!document.querySelector(${JSON.stringify(tools)}).querySelector("iframe[title]") && document.querySelector(${JSON.stringify(side + " textarea")})?.checkVisibility()`),
      "Opening a side artifact must show its workspace preview above the still-open side composer");
    await click("body", "Fix with AI");
    await until(async () => (await textIn(side))?.includes("Scoped preview failure"), "The preview's fix draft should return to the originating side");
    assert.equal(await textIn(wide), "Parent draft after restart");

    let pendingCreate;
    const stopCreateIntercept = page.on("Fetch.requestPaused", ({ requestId, request }) => {
      const command = request.postData && JSON.parse(request.postData);
      if (!pendingCreate && command?.cmd === "create_conversation") pendingCreate = requestId;
      else void page.call("Fetch.continueResponse", { requestId });
    });
    await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Response" }] });
    await click("body", "New Chat");
    await until(() => pendingCreate, "The real new chat creation response should be in flight");
    assert.equal(await page.evaluate('!!document.querySelector("main textarea:not([disabled]):not([readonly])")'), false,
      "The old main composer must stop accepting input as soon as a new chat is requested");
    await page.call("Fetch.continueResponse", { requestId: pendingCreate });
    await ready();
    await until(async () => await textIn(wide) === "", "The actual newly created chat should have its own empty draft");
    stopCreateIntercept();
    await page.call("Fetch.disable");
    await fill(wide, "New chat draft");
    await page.call("Input.insertText", { text: " is owned" });
    assert.equal(await textIn(wide), "New chat draft is owned");
    await selectHistory(parent.title);
    await until(async () => await textIn(wide) === "Parent draft after restart", "Returning to the original parent should preserve its draft");

    await t.test("a side task opens its conversation's trace without switching the main chat", async () => {
      const execId = "side-trace-check";
      const workspace = path.join(documents, "trace-workspace");
      await mkdir(workspace);
      await client.command("bind_workspace", { conversationId: parent.id, workspaceRoot: workspace });
      const execution = client.command("execute_terminal_command", {
        req: { execId, conversationId: child.id, command: "pwd", timeoutSecs: 5 },
      });
      const observed = await until(async () => {
        const ask = (await client.command("list_pending_asks")).find((item) => item.conversationId === child.id);
        if (ask) await client.command("resolve_ask", { requestId: ask.requestId, approved: true, decision: { decision: "approve_once" } });
        return (await client.command("list_background_tasks")).find((item) => item.taskId === "term:" + execId);
      }, "The actual terminal command must create a side-owned task");
      assert.equal((await execution).exitCode, 0);
      assert.equal(observed.conversationId, child.id);
      assert.equal(observed.runId, null);

      // UI-04-REG: the task drawer's single entry is the TopNav background-task button.
      await click("body", "Toggle Todos and Work Tasks");
      await click("body", "Workflows");
      await click('[data-testid="bg-task-card-term:side-trace-check"]', "Trace");
      await until(() => page.evaluate('[...document.querySelectorAll("button")].some((el) => el.checkVisibility() && el.textContent.trim() === "Report Issue")'), "Trace must open for a task with only a conversation ID");
      await click("body", "Refresh");
      await click("body", "Report Issue");
      const saved = await report("The side task has a persisted trace");
      assert.equal(saved.conversationId, child.id);
      assert.equal(saved.runId, failedSide.payload.runId, "The trace should report its actual side error");
      assert.equal(await textIn(wide), "Parent draft after restart", "Inspecting a side task must preserve the main chat selection");
    });

    await t.test("a side skills drawer closes when its owner leaves the workspace", async () => {
      await key("Escape", "Escape");
      await selectHistory(parent.title);
      await ready();
      await click(wide, "Open a side chat");
      await click(side, "Skills");
      await click(side, "Skills Library");
      await key("O", "KeyO", 10);
      await until(async () => await textIn(wide) === "", "The global new-chat shortcut should select a new owner");
      await until(() => page.evaluate('!document.querySelector(\'[role="dialog"][aria-label="Skills Library"]\')'), "Changing the main owner must close the previous side skill drawer");
      assert.ok((await tree(child.id)).conversation.skillId);
      await key("Escape", "Escape");
    });

    await t.test("a delayed rename updates only the chat that was renamed", async () => {
      const other = (await list()).find((c) => c.id !== parent.id && !c.parentConversationId);
      assert.ok(other);
      const otherTitle = "Unrelated rename destination";
      await client.command("rename_conversation", { conversationId: other.id, title: otherTitle });
      await page.call("Page.reload", { ignoreCache: true });
      await ready();
      await selectHistory(parent.title);
      await until(() => page.evaluate(`document.querySelector("main")?.getAttribute("aria-label") === ${JSON.stringify(parent.title)}`), "The parent must be selected before it is renamed");
      let pendingRename;
      const release = page.on("Fetch.requestPaused", ({ requestId, request }) => {
        if (!pendingRename && JSON.parse(request.postData ?? "{}").cmd === "rename_conversation") pendingRename = requestId;
        else void page.call("Fetch.continueResponse", { requestId });
      });
      await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Response" }] });
      try {
        const point = await historyPoint(parent.title);
        await page.call("Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
        await click("aside .group:hover", "Rename conversation");
        await page.evaluate('document.activeElement.select()');
        await page.call("Input.insertText", { text: "Renamed original parent" });
        await key("Enter", "Enter");
        await until(() => pendingRename, "The server should have processed the rename while the browser awaits its response");
        await selectHistory(otherTitle);
        await until(() => page.evaluate(`document.querySelector("main")?.getAttribute("aria-label") === ${JSON.stringify(otherTitle)}`), "The unrelated chat must be visible before the rename response arrives");
        await page.call("Fetch.continueResponse", { requestId: pendingRename });
        await until(() => historyPoint("Renamed original parent"), "The original title should update in history");
        assert.equal(await page.evaluate(`document.querySelector("main")?.getAttribute("aria-label") === ${JSON.stringify(otherTitle)}`), true);
        assert.equal((await tree(other.id)).conversation.title, otherTitle);
      } finally {
        release();
        await page.call("Fetch.disable");
      }
    });

    await t.test("each chat preview uses its own versions while a main response finishes", async (t) => {
      const peer = await client.command("create_conversation", { title: "Other version history", activeModel: BENCH_MODEL });
      const owner = await client.command("create_conversation", { title: "Version isolation", activeModel: BENCH_MODEL });
      await page.call("Page.reload", { ignoreCache: true });
      await ready();
      await selectHistory(owner.title);
      await until(() => page.evaluate(`document.querySelector("main")?.getAttribute("aria-label") === ${JSON.stringify(owner.title)}`), "Select the new version history");
      await click(wide, "Open a side chat");
      await until(() => page.evaluate(`document.querySelector(${JSON.stringify(side + " textarea")})?.checkVisibility()`), "The side should fork before the main creates an artifact");
      const markdown = (...titles) => titles.map((title) => "```html\n<h1>" + title + "</h1><p>Rendered content for " + title + "</p>\n```").join("\n\n");
      gateway.on("versions-main", { chunks: [markdown("Main one", "Main two")] });
      gateway.on("versions-side", { chunks: [markdown("Side one", "Side two")] });
      gateway.on("versions-followup", { chunks: [markdown("Main four")] });
      let resume;
      gateway.on("versions-late", {
        chunks: ["Preparing the main preview.\n", markdown("Main three")],
        pauseBeforeChunk: { index: 1, resume: new Promise((resolve) => { resume = resolve; }) },
      });
      const versionSelect = 'select[aria-label="Select artifact version"]';
      const versions = () => page.evaluate(`[...(document.querySelector(${JSON.stringify(versionSelect)})?.options ?? [])].map((o) => o.textContent.split(" · ")[1])`);
      const visiblePreview = () => page.evaluate('[...document.querySelectorAll("iframe[title]")].find((frame) => frame.checkVisibility({visibilityProperty:true}))?.title');
      const expectPreview = async (selected, expected) => {
        try {
          await until(async () => (await versions()).includes(expected.at(-1)) && await visiblePreview() === selected,
            "The preview should show " + selected + " from the expected history");
        } catch (error) {
          throw new Error(`${error.message}; actual versions=${JSON.stringify(await versions())}, selected=${await visiblePreview()}`, { cause: error });
        }
        assert.deepEqual(await versions(), expected);
        const selectedLabel = await page.evaluate(`document.querySelector(${JSON.stringify(versionSelect)}).selectedOptions[0].textContent`);
        assert.equal(selectedLabel, `v${expected.indexOf(selected) + 1} · ${selected}`);
        await until(async () => await previewBody(page) === selected + "\n\nRendered content for " + selected,
          "The isolated iframe must render the actual body of " + selected);
      };
      const submit = async (scope, tag) => { await fill(scope, "[[" + tag + "]]"); await click(scope, "Send message"); };
      await submit(wide, "versions-main");
      await until(() => page.evaluate('document.querySelector("main")?.textContent.includes("Main two")'), "Both main artifacts should stream into the main transcript");
      await submit(side, "versions-side");
      await until(() => page.evaluate(`document.querySelector(${JSON.stringify(side)})?.textContent.includes("Side two")`), "Both side artifacts should stream into the side transcript");
      try {
        await submit(wide, "versions-late");
        await until(() => gateway.byTag("versions-late").some((r) => r.chunksWritten === 1), "The late main artifact must remain in flight");
        await click(side, "Open Preview");
        await until(async () => await visiblePreview() === "Side one", "The sandbox should first display the explicitly opened side artifact");
        await t.test("the side version list contains only side artifacts", async () => {
          assert.deepEqual(await versions(), ["Side one", "Side two"]);
        });
        resume();
        await until(() => page.evaluate('[...document.querySelectorAll("main button")].every((b) => b.getAttribute("aria-label") !== "Stop response") && document.querySelector("main")?.textContent.includes("Main three")'),
          "The late main response must visibly complete before rechecking the side preview");
        await t.test("a completed main artifact preserves the open side preview and its version selection", async () => {
          assert.equal(await visiblePreview(), "Side one");
          await page.evaluate(`document.querySelector(${JSON.stringify(versionSelect)}).focus()`);
          for (const [text, code, windowsVirtualKeyCode] of [["v", "KeyV", 86], ["2", "Digit2", 50]]) {
            await page.call("Input.dispatchKeyEvent", { type: "keyDown", key: text, code, windowsVirtualKeyCode, text });
            await page.call("Input.dispatchKeyEvent", { type: "keyUp", key: text, code, windowsVirtualKeyCode });
          }
          await until(async () => await visiblePreview() === "Side two", "Selecting the next version should display the second side artifact");
        });
        await click(wide, "Open a side chat");
        await fill(side, "Side draft beside its preview");
        await click(side, "Close side chat");
        await until(async () => await visiblePreview() === "Side two", "Closing the reopened side chat must reveal its selected preview version");
        await submit(wide, "versions-followup");
        await until(() => page.evaluate('[...document.querySelectorAll("main button")].every((b) => b.getAttribute("aria-label") !== "Stop response") && document.querySelector("main")?.textContent.includes("Main four")'), "A later main run should finish with another main artifact");
        assert.equal(await visiblePreview(), "Side two");
        assert.deepEqual(await versions(), ["Side one", "Side two"]);
        await t.test("a later artifact from the same side keeps its explicitly selected version", async (t) => {
          const child = (await list()).find((chat) => chat.parentConversationId === owner.id);
          let previousAssistant;
          for (const releaseAt of ["after done", "before done"]) await t.test(`an empty hydration response arriving ${releaseAt} cannot lose the finished artifact`, async () => {
            const beginOutput = Promise.withResolvers(), finishOutput = Promise.withResolvers();
            let held, interceptionError, caseError;
            const offFetch = page.on("Fetch.requestPaused", (event) => {
              const command = JSON.parse(event.request.postData);
              if (!held && command.cmd === "get_conversation_tree" && command.args.conversationId === child.id) {
                held = event;
                return;
              }
              page.call("Fetch.continueResponse", { requestId: event.requestId }).catch((error) => { interceptionError = error; });
            });
            let started;
            gateway.on("versions-side-later", async () => {
              await beginOutput.promise;
              return { chunks: [markdown("Side three"), ""], pauseBeforeChunk: { index: 1, resume: finishOutput.promise } };
            });
            await page.call("Network.enable");
            await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Response" }] });
            // Both panes share one ordered SSE stream. A later main reply rendered in the DOM
            // proves the earlier side delta/done handler ran; plain text adds no preview version.
            const browserBarrier = async (stage) => {
              const text = `Browser observed side ${stage} (${releaseAt})`;
              gateway.on("versions-barrier", { chunks: [text] });
              await until(() => page.evaluate('[...document.querySelectorAll("main button")].every((b) => b.getAttribute("aria-label") !== "Stop response")'),
                "The preceding main barrier must have finished before starting another");
              await submit(wide, "versions-barrier");
              await until(() => page.evaluate(`document.querySelector("main")?.textContent.includes(${JSON.stringify(text)})`),
                "The browser must render the real main reply after side " + stage);
              await page.evaluate("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))");
            };
            try {
              started = previousAssistant
                ? await client.command("retry_message_with_model", { req: { conversationId: child.id, targetAssistantId: previousAssistant, model: BENCH_MODEL, enableThinking: false, enableBrowser: false } })
                : (await client.send(child.id, "[[versions-side-later]]")).started;
              previousAssistant = started.assistantMessageId;
              await until(() => { if (interceptionError) throw interceptionError; return held; }, "The browser must request the externally started assistant node");
              const body = await page.call("Fetch.getResponseBody", { requestId: held.requestId });
              const snapshot = JSON.parse(body.base64Encoded ? Buffer.from(body.body, "base64").toString() : body.body);
              assert.equal(snapshot.nodes[started.assistantMessageId].content, "", "The held response must contain the actual empty assistant node");
              beginOutput.resolve();
              assert.ok(await client.waitFor((e) => e.event === "run:delta" && e.payload.runId === started.runId && e.payload.delta.includes("Side three"), 10000));
              await browserBarrier("delta");
              const releaseTree = async () => {
                let loaded = false;
                const offLoaded = page.on("Network.loadingFinished", ({ requestId }) => { if (requestId === held.networkId) loaded = true; });
                try {
                  await page.call("Fetch.continueResponse", { requestId: held.requestId });
                  await until(() => loaded, "The held tree response must reach the browser");
                  await page.evaluate("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))");
                } finally { offLoaded(); }
              };
              if (releaseAt === "before done") {
                assert.equal(client.events.some((e) => e.event === "run:done" && e.payload.runId === started.runId), false);
                await releaseTree();
              }
              finishOutput.resolve();
              assert.ok(await client.waitFor((e) => e.event === "run:done" && e.payload.runId === started.runId, 10000));
              await browserBarrier("done");
              if (releaseAt === "after done") await releaseTree();
              await expectPreview("Side two", ["Side one", "Side two", "Side three"]);
            } catch (error) {
              caseError = error;
            } finally {
              await cleanupResources([
                () => { beginOutput.resolve(); finishOutput.resolve(); offFetch(); },
                () => page.call("Fetch.disable"),
                () => page.call("Network.disable"),
                () => { if (interceptionError) throw interceptionError; },
              ], caseError);
            }
          });
        });
        await t.test("returning from a different main chat restores the selected side owner and version", async (t) => {
          await selectHistory(peer.title);
          gateway.on("versions-peer", { chunks: [markdown("Peer draft", "Peer latest")] });
          await submit(wide, "versions-peer");
          await expectPreview("Peer latest", ["Peer draft", "Peer latest"]);
          await t.test("retrying a branch removes its previously selected artifact from both the picker and iframe", async () => {
            await click(wide, "Open Preview");
            await expectPreview("Peer draft", ["Peer draft", "Peer latest"]);
            const last = (await tree(peer.id)).activePath.at(-1);
            assert.equal(last.role, "assistant");
            gateway.on("versions-peer", { chunks: [markdown("Peer revised", "Peer final")] });
            await client.command("retry_message_with_model", {
              req: { conversationId: peer.id, targetAssistantId: last.id, model: BENCH_MODEL, enableThinking: false, enableBrowser: false },
            });
            await expectPreview("Peer final", ["Peer revised", "Peer final"]);
          });
          await selectHistory(owner.title);
          await expectPreview("Side two", ["Side one", "Side two", "Side three"]);
        });
        await click(wide, "Open a side chat");
        await until(async () => await textIn(side) === "Side draft beside its preview", "Reopening after the later stream must restore the side draft");
        await click(side, "Close side chat");
        // The virtualized transcript returns at its latest reply. Reveal the first artifact's
        // actual message before clicking its preview, independently of the composer height.
        const firstArtifactMessage = (await tree(owner.id)).activePath.find((message) => message.content.includes("<h1>Main one</h1>"));
        assert.ok(firstArtifactMessage);
        assert.ok(await page.evaluate(`(() => {
          let node = document.querySelector("main article");
          while (node && getComputedStyle(node).overflowY !== "auto") node = node.parentElement;
          if (!node) return false;
          node.scrollTop = 0;
          return true;
        })()`), "The real transcript has a scroll container");
        await click(`main article[data-message-id="${firstArtifactMessage.id}"]`, "Open Preview");
        await expectPreview("Main one", ["Main one", "Main two", "Main three", "Main four"]);
        assert.deepEqual(await versions(), ["Main one", "Main two", "Main three", "Main four"]);

        await t.test("an older selection offers a direct jump to its latest version", async () => {
          await click("body", "View v4");
          await until(async () => await visiblePreview() === "Main four", "The latest version should appear after the explicit click");
          assert.equal(await page.evaluate('[...document.querySelectorAll("[role=status]")].some((el) => el.checkVisibility() && el.textContent.includes("A newer version is available"))'), false);
        });
        await t.test("a lost session cookie is renewed silently and the open side chat keeps working", async () => {
          await click(wide, "Open a side chat");
          await click(side, "Open Preview");
          await until(async () => await visiblePreview() === "Side one", "A side preview must be visible before the cookie is lost");
          await page.call("Network.clearBrowserCookies");
          await click(side, "Close side chat");
          await click(wide, "Open a side chat");
          await click(side, "Open Preview");
          await until(async () => await visiblePreview() === "Side one", "The side chat must reload its preview through a renewed session");
          assert.equal(await page.evaluate("!!document.querySelector('[data-testid=web-unlock-screen]')"), false, "ADR-011: no unlock screen");
          const cookies = (await page.call("Network.getCookies", { urls: [server.baseUrl] })).cookies;
          assert.ok(cookies.some(({ name, httpOnly }) => name.startsWith("noexp_session") && httpOnly), "a new HttpOnly session cookie was issued");
        });
      } finally {
        resume();
      }
    });

  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => client?.close(),
      () => server?.stop(),
      () => gateway.close(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});

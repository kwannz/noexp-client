// 职责：在真实服务端、SQLite、Git 和 Chromium 中验证工作区工具面板。
// 边界与依赖：独立临时工作区；通过真实表结构故障验证读取失败与重试界面。
// 核心不变量：草稿按会话隔离，空状态和失败可见，故障注入连接有界等待活动数据库写入。
import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { DatabaseSync } from "node:sqlite";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { APPROVE_ONCE, makeWorkspace, plainTurn, toolTurn } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, clickElement, holdCommand, pressKey, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";

const TOOLS = '[data-workspace-region="tools"]';
const SWITCHER = '[data-testid="narrow-pane-switcher"]';
const BAR = '[data-testid="fanout-comparison-bar"]';

test("[UX-01] tool panes: unbound empty state, focus after close and cancel, 390px layout, fanout states and per-task drafts", async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  // Test mode never discovers the host ego lite; an explicit binary would make the Browser tab open it.
  if (process.env.EGO_BROWSER_BIN) return t.skip("EGO_BROWSER_BIN would let the Browser tab start a real ego lite");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-tool-panes-"));
  const gateway = await createGateway();
  let server, client, browser;
  let bodyError;
  try {
    const distDir = await ensureTestDistDir(path.join(dir, "dist"));
    const documents = path.join(dir, "documents");
    await mkdir(documents);
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port,
      extraEnv: { NOEXP_WORKSPACE_DOCUMENTS_DIR: documents } });
    client = await connect(server, gateway.baseUrl);
    const unbound = await client.command("create_conversation", { title: "Unbound task", activeModel: BENCH_MODEL });
    const bound = await client.command("create_conversation", { title: "Bound task", activeModel: BENCH_MODEL });
    await client.command("set_conversation_permission", { conversationId: bound.id, mode: "collaborate" });
    const repo = makeWorkspace(dir, "repo", { "notes.txt": "fanout fixture\n" });
    await client.command("bind_workspace", { conversationId: bound.id, workspaceRoot: repo });
    // A second bound task with its own comparison, so two tasks can each have a late merge or discard.
    const second = await client.command("create_conversation", { title: "Second fanout task", activeModel: BENCH_MODEL });
    await client.command("bind_workspace", { conversationId: second.id, workspaceRoot: makeWorkspace(dir, "repo-second", { "notes.txt": "second fixture\n" }) });
    // Two more bound tasks for Review: the first gets a real turn checkpoint, the second its own change.
    const reviewA = await client.command("create_conversation", { title: "Review task A", activeModel: BENCH_MODEL });
    const reviewB = await client.command("create_conversation", { title: "Review task B", activeModel: BENCH_MODEL });
    await client.command("bind_workspace", { conversationId: reviewA.id, workspaceRoot: makeWorkspace(dir, "repo-a", { "a.txt": "a\n" }) });
    const repoB = makeWorkspace(dir, "repo-b", { "b.txt": "b\n" });
    await client.command("bind_workspace", { conversationId: reviewB.id, workspaceRoot: repoB });
    writeFileSync(path.join(repoB, "b.txt"), "changed only in task B\n");

    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    await page.call("Page.navigate", { url: server.baseUrl });
    const click = (scope, label) => clickButton(page, scope, label);
    const key = (value, code, modifiers = 0) => pressKey(page, value, code, modifiers);
    const js = (expression) => page.evaluate(expression);
    const visible = (selector) => js(`!!document.querySelector(${JSON.stringify(selector)})?.checkVisibility()`);
    // True when keyboard focus is on the element with this test id or accessible name.
    const focusedOn = (name) => js(`(() => { const el = document.activeElement;
      return el?.dataset?.testid === ${JSON.stringify(name)} || el?.getAttribute("aria-label") === ${JSON.stringify(name)}; })()`);
    const select = async (title) => {
      await selectHistoryItem(page, title);
      await until(() => js(`(() => { const m = document.querySelector("main"); return m?.getAttribute("aria-label") === ${JSON.stringify(title)} || Boolean(m?.textContent.includes(${JSON.stringify(title)})); })()`), "The selected task should load: " + title);
    };
    // The browser tab is named "ego lite", with its session count once a session exists.
    const tabLabel = (tab) => tab !== "ego lite" ? tab
      : js(`[...document.querySelectorAll('${TOOLS} button')].map((b) => b.textContent.trim()).find((text) => text.startsWith("ego lite")) ?? "ego lite"`);
    const openTool = async (tab) => {
      if (!(await visible(TOOLS))) await click("body", "Toggle right workspace");
      await click(TOOLS, await tabLabel(tab));
    };
    const typeInto = async (selector, text) => {
      await until(() => js(`(() => { const el = document.querySelector(${JSON.stringify(selector)});
        if (!el?.checkVisibility()) return false; el.focus(); el.select(); return true; })()`), "The input should be visible: " + selector);
      await page.call("Input.insertText", { text });
    };
    const valueOf = (selector) => js(`document.querySelector(${JSON.stringify(selector)})?.value`);
    const noHorizontalOverflow = () => js(`(() => {
      const tools = document.querySelector(${JSON.stringify(TOOLS)});
      return document.documentElement.scrollWidth <= innerWidth && tools.getBoundingClientRect().right <= innerWidth + 0.5
        && tools.scrollWidth <= tools.clientWidth + 1;
    })()`);

    await until(() => js("document.querySelector('aside')?.textContent.includes('Unbound task')"), "History should list both tasks");
    await select(unbound.title);
    await page.call("Emulation.setDeviceMetricsOverride", { width: 1024, height: 800, deviceScaleFactor: 1, mobile: false });

    await t.test("an unbound task shows bind prompts, not failures, in Review, Terminal and Files", async () => {
      await openTool("Review");
      await until(() => js(`document.querySelector('[data-testid="review-pane"]')?.textContent.includes("No workspace bound")`), "Review shows its bind prompt");
      await openTool("Terminal");
      assert.match(await js(`document.querySelector('[data-testid="terminal-pane"]').textContent`), /No workspace bound/);
      await openTool("Files");
      assert.equal(await visible('[data-testid="files-open-folder"]'), true);
      assert.equal(await js(`[...document.querySelectorAll('${TOOLS} [role="alert"], [data-testid="review-error"]')].some((el) => el.checkVisibility())`), false);
    });

    await t.test("closing the workspace returns focus to the control that opened it", async () => {
      await click("body", "Close right workspace");
      await click("body", "Toggle right workspace");
      await until(() => visible(TOOLS), "The workspace should open");
      await click(TOOLS, "Close right workspace");
      await until(() => focusedOn("Toggle right workspace"), "Focus must return to the workspace toggle", 2000);
      // P9-CHROME: Skills is now a full page, including from the compact icon rail.
      await clickElement(page, '[data-tool-entry="skills"]');
      await until(() => js(`document.querySelector('[data-testid="entity-view"]')?.contains(document.activeElement)`), "Keyboard focus enters the Skills page", 2000);
      await clickElement(page, '[data-testid="entity-back"]');
      await until(() => js(`document.activeElement?.dataset.toolEntry === "skills" && document.activeElement.checkVisibility()`), "Returning from Skills restores focus to its rail opener", 2000);
    });

    await page.call("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await t.test("terminal stop is reachable by keyboard and focus returns to the command input", async () => {
      await select(bound.title);
      await openTool("Terminal");
      await typeInto('[data-testid="terminal-command-input"]', "sleep 30");
      await key("Enter", "Enter");
      const ask = await client.waitFor((event) => event.event === "ask:required" && event.payload.conversationId === bound.id, 10000);
      assert.ok(ask, "The real permission gate must ask before running the command");
      await client.command("resolve_ask", { requestId: ask.payload.requestId, approved: true, decision: { decision: "approve_once" }, note: null });
      await until(() => visible('[data-testid="terminal-stop-button"]'), "The running command shows Stop");
      assert.equal(await focusedOn("terminal-command-input"), true, "Running keeps focus in the command input");
      await key("Tab", "Tab");
      assert.equal(await focusedOn("terminal-stop-button"), true, "Tab reaches Stop from the command input");
      await key(" ", "Space");
      await until(() => js(`document.querySelector('[data-testid="terminal-pane"]').textContent.includes("Cancelled")`), "The command is cancelled");
      await until(() => focusedOn("terminal-command-input"), "Focus returns to the command input after Stop", 2000);
    });

    await t.test("terminal and browser inputs stay with their own task across switches", async () => {
      const command = '[data-testid="terminal-command-input"]', address = 'input[aria-label="Browser address"]';
      await typeInto(command, "echo draft-bound");
      await openTool("ego lite");
      await typeInto(address, "https://bound.example.test/");
      await select(unbound.title);
      await openTool("ego lite");
      assert.equal(await valueOf(address), "", "Another task starts with its own empty address");
      await typeInto(address, "https://unbound.example.test/");
      await openTool("Terminal");
      assert.equal(await valueOf(command), "");
      await typeInto(command, "echo draft-unbound");
      await select(bound.title);
      await openTool("Terminal");
      assert.equal(await valueOf(command), "echo draft-bound");
      await openTool("ego lite");
      assert.equal(await valueOf(address), "https://bound.example.test/");
      await select(unbound.title);
      await openTool("ego lite");
      assert.equal(await valueOf(address), "https://unbound.example.test/");
      await openTool("Terminal");
      assert.equal(await valueOf(command), "echo draft-unbound");
    });

    await select(bound.title);
    if (await visible(TOOLS)) await click(TOOLS, "Close right workspace");

    await t.test("a failed fanout read is shown with a retry, and a successful empty read shows nothing", async () => {
      const database = new DatabaseSync(server.dbPath);
      try {
        // The live backend may hold a short write transaction when fault injection starts.
        database.exec("PRAGMA busy_timeout = 5000");
        database.exec("ALTER TABLE fanout_sessions RENAME TO ux01_hidden_fanout_sessions");
        await select(unbound.title);
        await select(bound.title);
        await until(() => js(`document.querySelector(${JSON.stringify(BAR)})?.querySelector('[role="alert"]')?.checkVisibility()`), "The real read failure must be visible");
        database.exec("ALTER TABLE ux01_hidden_fanout_sessions RENAME TO fanout_sessions");
      } finally {
        database.close();
      }
      await click(BAR, "Retry");
      await until(async () => !(await visible(BAR)), "After a successful read with no comparison the bar is absent");
    });

    let sawRequests = 0;
    gateway.on("ux01-fanout-mixed", () => (++sawRequests === 1
      ? { status: 400, jsonBody: { error: { message: "Agent one rejected", code: "invalid_request_error" } } }
      : { chunks: ["Agent two is still working"], stallAfter: 1 }));
    gateway.on("ux01-fanout-ok", { chunks: ["Candidate reply."] });
    // On an empty task the folder tools sit in the environment switcher; otherwise they are inline.
    const revealFanoutButton = async () => {
      if (!(await visible('[data-testid="workspace-fanout-button"]'))) await clickElement(page, '[data-testid="environment-switcher"]');
    };
    // The environment popover stays open under a dialog opened from it; Escape dismisses it afterwards.
    const closeEnvironmentPopover = async () => {
      if (!(await visible('[data-testid="environment-popover"]'))) return;
      await key("Escape", "Escape");
      await until(async () => !(await visible('[data-testid="environment-popover"]')), "The environment popover closes");
    };
    const launch = async (prompt) => {
      await revealFanoutButton();
      await click("main", "Compare agent results");
      await typeInto('[data-testid="fanout-prompt-input"]', prompt);
      await click('[data-testid="fanout-launcher-modal"]', "Run Comparison");
    };

    // FLAKY-FANOUT-01: the popover's recent folders load after it opens. Rows that arrive above the
    // folder tools push "Compare agent results" down under a click already aimed at it.
    await t.test("the folder tools in the environment popover stay in place when its recent folders arrive", async () => {
      const recentFolders = await holdCommand(page, "browse_local_directories");
      await clickElement(page, '[data-testid="environment-switcher"]');
      await recentFolders.sent();
      const button = '[data-testid="environment-popover"] [data-testid="workspace-fanout-button"]';
      await until(() => visible(button), "The folder tools are shown while the recent folders load");
      const top = () => js(`document.querySelector(${JSON.stringify(button)}).getBoundingClientRect().top`);
      const before = await top();
      await recentFolders.release();
      await until(() => js(`[...document.querySelectorAll('[data-testid="environment-popover"] button[title]')]
        .some((row) => row.title.endsWith("/repo-second") && row.checkVisibility())`), "The recent folders are listed");
      assert.equal(await top(), before, "Compare agent results must not move when the recent folders arrive");
      await closeEnvironmentPopover();
    });

    await t.test("a running comparison can be left, shows a failed agent, and Discard cancels it with focus on the outcome", async () => {
      await launch("[[ux01-fanout-mixed]] compare");
      await until(() => sawRequests >= 2, "Both agents reach the gateway");
      await key("Escape", "Escape");
      await until(async () => !(await visible('[data-testid="fanout-launcher-modal"]')), "The launcher closes while agents run");
      await until(() => focusedOn("workspace-fanout-button"), "Closing the launcher returns focus to the button that opened it", 2000);
      await closeEnvironmentPopover();
      await until(() => js(`document.querySelector(${JSON.stringify(BAR)})?.textContent.includes("Running")`), "The bar shows the running comparison");
      const session = await until(async () => {
        const view = await client.command("get_fanout_session", { conversationId: bound.id, sessionId: null });
        return view?.branches.some((branch) => branch.status === "failed") ? view : null;
      }, "One agent fails at the gateway");
      const failed = session.branches.find((branch) => branch.status === "failed");
      await clickElement(page, `[data-testid="fanout-branch-tab-${failed.branchId}"]`);
      assert.ok(failed.error, "The server records why the agent failed");
      await until(() => js(`document.querySelector(${JSON.stringify(BAR)}).textContent.includes(${JSON.stringify(failed.error)})`), "The failed agent shows its gateway error");
      await click(BAR, "Discard All");
      await until(() => js(`document.activeElement?.textContent.includes("The comparison was discarded")`), "Focus moves to the discard outcome", 10000);
      const after = await client.command("get_fanout_session", { conversationId: bound.id, sessionId: null });
      assert.ok(!after || after.status === "discarded", "The server discarded the comparison");
    });

    await t.test("a finished comparison shows each agent's reply", async () => {
      await launch("[[ux01-fanout-ok]] compare");
      await until(() => js(`document.querySelector(${JSON.stringify(BAR)})?.textContent.includes("Candidate reply.")`), "The finished comparison shows the reply", 20000);
      assert.equal(await js(`!!document.querySelector(${JSON.stringify(BAR)}).querySelector('[role="alert"]')`), false);
    });

    await page.call("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 1, mobile: false });
    await t.test("at 390px every tool pane fits the viewport and closing returns keyboard focus", async () => {
      for (const tab of ["Files", "Terminal", "Review", "ego lite"]) {
        await click(SWITCHER, "Tools");
        await click(TOOLS, await tabLabel(tab));
        await until(noHorizontalOverflow, `${tab} must fit 390px without horizontal overflow`, 3000);
      }
      await click(SWITCHER, "Tools");
      await click(TOOLS, "Review");
      assert.equal(await js(`document.querySelector(${JSON.stringify(BAR)}).getBoundingClientRect().right <= innerWidth`), true, "The fanout bar fits 390px");
      await click(TOOLS, "Close right workspace");
      await until(() => js(`(() => { const el = document.activeElement;
        return el !== document.body && el.checkVisibility() && (document.querySelector(${JSON.stringify(SWITCHER)}).contains(el) || el === document.querySelector("main textarea")); })()`),
      "Closing the tools at 390px leaves keyboard focus on a visible control", 2000);
      // At 390px the sidebar is a drawer: open it from the top bar, then pick the Skills row.
      await click("header", "Toggle sidebar");
      await click("aside", "Skills Library");
      const skills = '[data-testid="entity-view"]';
      await until(() => js(`(() => { const d = document.querySelector(${JSON.stringify(skills)}); if (!d?.checkVisibility()) return false;
        const r = d.getBoundingClientRect(); return r.left >= -0.5 && r.right <= innerWidth + 0.5 && document.documentElement.scrollWidth <= innerWidth; })()`),
      "The Skills page fits 390px");
      await until(() => js(`document.querySelector(${JSON.stringify(skills)}).contains(document.activeElement)`), "Keyboard focus enters the Skills page", 2000);
      await clickElement(page, '[data-testid="entity-back"]');
      await until(async () => (await focusedOn("topnav-sidebar-toggle")) || js('document.activeElement === document.querySelector("main textarea")'),
        "Returning from Skills restores focus to the sidebar toggle or composer", 2000);
    });
    await page.call("Emulation.clearDeviceMetricsOverride");

    await t.test("a merge or discard that finishes after leaving its task stays with that task", async () => {
      await select(bound.title);
      await until(() => js(`document.querySelector(${JSON.stringify(BAR)})?.textContent.includes("Candidate reply.")`), "The finished comparison is shown");
      const merge = await holdCommand(page, "merge_fanout_branch");
      await click(BAR, "Merge Selected");
      await merge.sent();
      await select(unbound.title);
      await merge.release();
      assert.equal(await visible(BAR), false, "Another task never shows this comparison or its merge result");
      await select(bound.title);
      await until(() => visible(BAR), "Its own task shows the comparison again");
      const discard = await holdCommand(page, "discard_fanout");
      await click(BAR, "Discard All");
      await discard.sent();
      await select(unbound.title);
      await discard.release();
      assert.equal(await visible(BAR), false, "Another task never shows the discard outcome");
      await select(bound.title);
      await until(() => js(`document.querySelector(${JSON.stringify(BAR)})?.textContent.includes("The comparison was discarded")`),
        "The discard outcome is shown when its own task is shown again");
    });

    await t.test("late results of two tasks are each kept for their own task, and a late failure survives a failed read", async () => {
      const reply = () => js(`document.querySelector(${JSON.stringify(BAR)})?.textContent.includes("Candidate reply.")`);
      // The previous step left the first bound task shown.
      await launch("[[ux01-fanout-ok]] compare");
      await until(reply, "The first task's comparison finishes", 20000);
      const discard = await holdCommand(page, "discard_fanout");
      await click(BAR, "Discard All");
      await discard.sent();
      await select(second.title);
      await discard.release();
      await launch("[[ux01-fanout-ok]] compare");
      await until(reply, "The second task's comparison finishes", 20000);
      const merge = await holdCommand(page, "merge_fanout_branch");
      await click(BAR, "Merge Selected");
      await merge.sent();
      await select(unbound.title);
      // The real server discards the second comparison first, so the held merge then really fails.
      const view = await client.command("get_fanout_session", { conversationId: second.id, sessionId: null });
      await client.command("discard_fanout", { sessionId: view.sessionId });
      await merge.release();
      assert.equal(await visible(BAR), false, "The unbound task shows neither late result");
      await select(bound.title);
      await until(() => js(`document.querySelector(${JSON.stringify(BAR)})?.textContent.includes("The comparison was discarded")`),
        "The first task keeps its discard outcome although the second task's merge finished later");
      assert.equal(await visible('[data-testid="fanout-late-error"]'), false, "The first task never shows the second task's failure");
      const late = `document.querySelector('[data-testid="fanout-late-error"]')?.textContent ?? ""`;
      const database = new DatabaseSync(server.dbPath);
      try {
        // The live backend may hold a short write transaction when fault injection starts.
        database.exec("PRAGMA busy_timeout = 5000");
        database.exec("ALTER TABLE fanout_sessions RENAME TO ux01_hidden_fanout_sessions");
        await select(second.title);
        await until(() => js(`document.querySelector(${JSON.stringify(BAR)})?.textContent.includes("Could not read this task's parallel comparison")`),
          "The second task's read fails for real");
        // FE-STATE-05: the server's coded refusal (APP-400) is shown through its localized explanation.
        assert.match(await js(late), /failed after you left this task: Some required input is missing or invalid\./, "The late merge failure is still shown beside the read failure");
        database.exec("ALTER TABLE ux01_hidden_fanout_sessions RENAME TO fanout_sessions");
      } finally {
        database.close();
      }
      await click(BAR, "Retry");
      await until(async () => !(await js(`document.querySelector(${JSON.stringify(BAR)})?.textContent.includes("Could not read")`)), "The retried read succeeds");
      assert.match(await js(late), /Some required input is missing or invalid\./, "A successful read does not drop the late failure");
      await revealFanoutButton();
      await click("main", "Compare agent results");
      await until(() => visible('[data-testid="fanout-launcher-modal"]'), "The launcher opens");
      await key("Escape", "Escape");
      await until(async () => !(await visible('[data-testid="fanout-launcher-modal"]')), "The launcher closes without starting");
      await closeEnvironmentPopover();
      assert.match(await js(late), /Some required input is missing or invalid\./, "Opening and closing the launcher does not dismiss the late failure");
      await select(bound.title);
      await select(second.title);
      assert.equal(await visible(BAR), false, "Once seen and left, the late failure is not reported again");
    });

    await t.test("a rollback that finishes after leaving its task reports only in that task", async () => {
      const turn = await toolTurn(
        { client, gateway },
        reviewA.id,
        "ux01-review-turn",
        [{ name: "write", args: { path: "cp.txt", content: "cp\n" } }],
        { onApproval: APPROVE_ONCE, finalText: "Looked." },
      );
      assert.equal(turn.timedOut, false, "The real turn finishes");
      const status = await client.command("get_workspace_status", { conversationId: reviewA.id });
      assert.ok(status.checkpoints?.length > 0, "The real turn leaves a checkpoint");
      const pane = '[data-testid="review-pane"]', notice = '[data-testid="review-notice"]';
      await select(reviewA.title);
      await openTool("Review");
      await click(pane, "This turn");
      await clickElement(page, '[data-testid="review-rollback-button"]');
      const rollback = await holdCommand(page, "rollback_checkpoint");
      await clickElement(page, '[data-testid="review-confirm-rollback"]');
      await rollback.sent();
      await select(reviewB.title);
      await until(() => js(`document.querySelector(${JSON.stringify(pane)})?.textContent.includes("b.txt")`), "Task B shows its own change");
      await rollback.release();
      assert.equal(await visible(notice), false, "Task B never shows task A's rollback result");
      assert.equal(await js(`document.querySelector(${JSON.stringify(pane)}).textContent.includes("b.txt")`), true, "Task B keeps its own review");
      await select(reviewA.title);
      await until(() => visible(notice), "Task A shows its rollback result when shown again");
      // Once seen, the result is not reported again: leaving A and coming back shows no stale notice.
      await select(reviewB.title);
      await until(() => js(`document.querySelector(${JSON.stringify(pane)})?.textContent.includes("b.txt")`), "Task B shows its own change again");
      assert.equal(await visible(notice), false, "Task B still shows no rollback result");
      await select(reviewA.title);
      await until(() => js(`!document.querySelector(${JSON.stringify(pane)})?.textContent.includes("b.txt")`), "Task A's own review is shown");
      await js("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))");
      assert.equal(await visible(notice), false, "Task A's earlier rollback result does not reappear after A was left");
    });

    await t.test("a rollback result that lands while Review is hidden is kept until it is seen", async () => {
      const notice = '[data-testid="review-notice"]';
      // The previous step left task A shown with Review open.
      await clickElement(page, '[data-testid="review-rollback-button"]');
      const rollback = await holdCommand(page, "rollback_checkpoint");
      await clickElement(page, '[data-testid="review-confirm-rollback"]');
      await rollback.sent();
      await openTool("Terminal");
      await rollback.release();
      await select(reviewB.title);
      await select(reviewA.title);
      await openTool("Review");
      await until(() => visible(notice), "The unseen rollback result is shown when task A's Review is opened");
    });

    await t.test("a revert in another task does not drop a task's unseen rollback result", async () => {
      const pane = '[data-testid="review-pane"]', notice = '[data-testid="review-notice"]';
      const noticeText = () => js(`document.querySelector(${JSON.stringify(notice)})?.textContent ?? ""`);
      // Task B gets a real turn checkpoint and a change after it, so it has a file to revert.
      const turn = await toolTurn(
        { client, gateway },
        reviewB.id,
        "ux01-review-turn-b",
        [{ name: "write", args: { path: "cp-b.txt", content: "cp\n" } }],
        { onApproval: APPROVE_ONCE, finalText: "Looked." },
      );
      assert.equal(turn.timedOut, false, "Task B's real turn finishes");
      writeFileSync(path.join(repoB, "b.txt"), "changed in task B after its turn\n");
      // The previous step left task A shown with Review open; its rollback lands while Review is hidden.
      await clickElement(page, '[data-testid="review-rollback-button"]');
      const rollback = await holdCommand(page, "rollback_checkpoint");
      await clickElement(page, '[data-testid="review-confirm-rollback"]');
      await rollback.sent();
      await openTool("Terminal");
      await rollback.release();
      await select(reviewB.title);
      await openTool("Review");
      await until(() => js(`!!document.querySelector('[data-testid="review-revert-b.txt"]')?.checkVisibility()`), "Task B offers to revert b.txt");
      await clickElement(page, '[data-testid="review-revert-b.txt"]');
      await click(pane, "Confirm revert");
      await until(() => visible(notice), "Task B shows its own revert result");
      const revertNotice = await noticeText();
      await select(reviewA.title);
      await until(() => visible(notice), "Task A still shows its unseen rollback result after a revert ran in task B");
      assert.notEqual(await noticeText(), revertNotice, "Task A shows its own rollback result, not task B's revert result");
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

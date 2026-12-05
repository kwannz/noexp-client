// 职责：在真实应用验证计划审批、单次执行和输入框命令，并保留失败时的界面与后端证据。
// 边界与依赖：复用真实 Chromium、临时 SQLite、pi 与本地协议网关，不替换产品状态。
// 核心不变量：保留真实键鼠与原有时限；最终文本不等于运行完成，失败诊断不得覆盖原断言。
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickElement, pressKey, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";

const OUT_DIR = path.resolve(".test-cache/creao-workflow-run");

async function recordWorkflowFailure(page, client, conversationId, error, observations = {}) {
  const prefix = path.resolve("bench/results/p9-workflow-snapshots", `ui-failure-${Date.now()}`);
  await mkdir(path.dirname(prefix), { recursive: true });
  const [workflow, tasks] = await Promise.allSettled([
    client.command("get_workflow_state", { conversationId }), client.command("list_background_tasks"),
  ]);
  const dom = await page.evaluate(`(() => ({
    locale: document.documentElement.lang, storedLocale: localStorage.getItem("noexp-locale"),
    buttons: [...document.querySelectorAll('[data-testid="workflow-run-approved"]')].map((el) => ({
      disabled: el.disabled, visible: el.checkVisibility(), text: el.textContent, html: el.outerHTML,
    })),
    hints: [...document.querySelectorAll('[data-testid="workflow-run-hint"]')].map((el) => el.textContent),
    composer: document.querySelector('.workspace-composer textarea')?.value,
    activeElement: document.activeElement?.outerHTML,
    inputTrace: window.workflowInputTrace,
    summary: document.querySelector('[data-testid="workflow-summary-input"]')?.value,
    dialogs: [...document.querySelectorAll('[role="dialog"]')].map((el) => ({ visible: el.checkVisibility(), text: el.textContent })),
    html: document.body.innerHTML,
  }))()`);
  const events = client.events.filter((event) => event.payload?.conversationId === conversationId
    && ["run:phase", "run:done", "run:error", "background:task_updated"].includes(event.event));
  await writeFile(`${prefix}.json`, JSON.stringify({ error: String(error?.stack ?? error), workflow, tasks, events, dom, observations }, null, 2));
  const screenshot = await page.call("Page.captureScreenshot", { format: "png" });
  await writeFile(`${prefix}.png`, Buffer.from(screenshot.data, "base64"));
  console.error(`Workflow failure evidence: ${prefix}.json`);
}

test.after(async () => {
  await rm(OUT_DIR, { recursive: true, force: true });
});

test("[CREAO-12] `/workflow run` is found as one command and leaves the rest of the line in the draft", async () => {
  const { composerCommands, findDraftCommand } = await bundleAndImport(
    OUT_DIR, "src/features/chat/composerCommands.ts", "composerCommands.mjs");
  const commands = composerCommands({ onOpenWorkflows: () => {}, onRunWorkflow: () => {} });
  const run = findDraftCommand("Draft\n  /WORKFLOW RUN Review release notes", commands);
  assert.equal(run.command.name, "/workflow run");
  assert.equal(run.remainingDraft, "Draft\n  Review release notes");
  assert.equal(findDraftCommand("/workflow run", commands).remainingDraft, "");
  // A longer word is not the two-word command: `/workflow` takes the line and `runner` stays.
  const runner = findDraftCommand("/workflow runner", commands);
  assert.equal(runner.command.name, "/workflow");
  assert.equal(runner.remainingDraft, "runner");
  assert.equal(findDraftCommand("/workflow", commands).command.name, "/workflow");
  assert.equal(findDraftCommand("Please /workflow run it", commands), null);
  assert.equal(findDraftCommand("/workflow run", composerCommands({})).command.run, undefined,
    "without a chat the command is found but cannot run");
});

test("[CREAO-12] a run started outside the composer keeps text streamed before the open chat loaded its reply, once", async () => {
  const [{ createRunStreamCoordinator, insertSendPlaceholderNodes }, { useRunStore }] = await Promise.all([
    bundleAndImport(OUT_DIR, "src/app/runStreamBuffer.ts", "runStreamBuffer.mjs"),
    bundleAndImport(OUT_DIR, "src/core/runStore.ts", "runStore.mjs"),
  ]);
  useRunStore.getState().resetAll();
  const conversation = { id: "conv-plan", title: "Plan chat", activeModel: BENCH_MODEL, skillId: null, rootMessageId: null,
    createdAt: "2026-12-03T00:00:00Z", updatedAt: "2026-12-03T00:00:00Z", tags: [] };
  const emptyTree = { conversation, nodes: {}, activePath: [], budget: { totalContextTokens: 0 }, interruptedRuns: [] };
  // What the server answers once the run has started: the request and an empty reply node.
  const serverTree = () => insertSendPlaceholderNodes(emptyTree, { conversation, conversationId: "conv-plan", parentId: null,
    userMessageId: "u-1", assistantMessageId: "a-1", userContent: "Plan summary", attachments: [], model: BENCH_MODEL });
  let tree = emptyTree;
  const frames = [];
  const coordinator = createRunStreamCoordinator({
    setTreeView: (update) => { tree = typeof update === "function" ? update(tree) : update; },
    onSequenceGap: () => assert.fail("no sequence gap"),
    scheduleFrame: (cb) => frames.push(cb),
    cancelFrame: () => {},
  });
  const ids = { runId: "run-plan", conversationId: "conv-plan", messageId: "a-1" };
  const flush = () => { while (frames.length) frames.shift()(); };
  coordinator.handlePhase({ ...ids, phase: "streaming", detail: null, seq: 1, terminal: false });
  // The first text arrives while the chat has no node for the reply yet...
  coordinator.handleDelta({ ...ids, delta: "Plan step opens.", seq: 2 });
  flush();
  // ...then the chat loads the reply node from the server (still empty) and reconciles it.
  tree = serverTree();
  coordinator.adoptLoadedReply("conv-plan", "a-1");
  assert.equal(tree.nodes["a-1"].content, "Plan step opens.", "text received before the load is kept");
  coordinator.handleDelta({ ...ids, delta: " Plan step done.", seq: 3 });
  // The next text is still buffered when a second load arrives that already contains it.
  tree = { ...tree, nodes: { ...tree.nodes, "a-1": { ...tree.nodes["a-1"], content: "Plan step opens. Plan step done." } } };
  tree.activePath = tree.activePath.map((n) => tree.nodes[n.id]);
  coordinator.adoptLoadedReply("conv-plan", "a-1");
  flush();
  assert.equal(tree.nodes["a-1"].content, "Plan step opens. Plan step done.", "buffered text the load already holds is not applied twice");
  assert.equal(coordinator.handleDone({ ...ids, usage: null, budget: tree.budget, groundingWarnings: [], seq: 4, terminal: true }).applied, true);
  assert.equal(tree.nodes["a-1"].content, "Plan step opens. Plan step done.");
  coordinator.dispose();
});

async function runWorkflowUi(t, deferApproval = false) {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-workflow-run-"));
  const gateway = await createGateway();
  let server, client, browser, heldApproval, heldRefresh, heldSave, interceptionError;
  t.after(() => cleanupResources([
    () => heldSave ? page.call("Fetch.continueResponse", { requestId: heldSave.requestId }) : undefined,
    () => heldRefresh ? page.call("Fetch.continueResponse", { requestId: heldRefresh.requestId }) : undefined,
    () => heldApproval ? page.call("Fetch.continueResponse", { requestId: heldApproval.requestId }) : undefined,
    () => browser?.stop(),
    () => client?.close(),
    () => server?.stop(),
    () => gateway.close(),
    // The browser and the server write into this folder until they stop (hooks run in order).
    () => rm(dir, { recursive: true, force: true }),
  ]));
  const distDir = await ensureTestDistDir(path.join(dir, "dist"));
  server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port });
  client = await connect(server, gateway.baseUrl);
  let release = null;
  // The first text goes out at once, before the open chat has loaded the reply's node; the rest waits.
  gateway.on("WF_RUN", () => ({ chunks: ["Plan step opens.", " Plan step done."], pauseBeforeChunk: { index: 1, resume: new Promise((r) => { release = r; }) } }));
  const conv = await client.command("create_conversation", { title: "Plan chat", activeModel: BENCH_MODEL });

  browser = await startTestChromium(executable, path.join(dir, "chromium"));
  const page = await browser.open("about:blank");
  const errors = [];
  const commands = [];
  const commandIds = new Set();
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
  page.on("Network.requestWillBeSent", ({ requestId, request }) => {
    if (!request.url.endsWith("/api/command") || !request.postData) return;
    const { cmd, args } = JSON.parse(request.postData);
    commandIds.add(requestId);
    commands.push({ requestId, cmd, ...(cmd === "save_workflow_plan" ? { args } : {}), event: "sent", at: Date.now() });
  });
  page.on("Network.responseReceived", ({ requestId, response }) => {
    if (commandIds.has(requestId)) commands.push({ requestId, event: "response", status: response.status, at: Date.now() });
  });
  page.on("Network.loadingFinished", ({ requestId }) => {
    if (commandIds.has(requestId)) commands.push({ requestId, event: "finished", at: Date.now() });
  });
  await page.call("Runtime.enable");
  await page.call("Network.enable");
  await page.call("Page.enable");
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: `
    localStorage.setItem("noexp-locale", "en");
    window.workflowInputTrace = [];
    for (const type of ["focusin", "focusout", "input", "keydown", "keyup"]) {
      document.addEventListener(type, (event) => {
        const element = document.activeElement;
        window.workflowInputTrace.push({
          at: performance.now(), type, key: event.key,
          active: element?.tagName, testId: element?.dataset.testid,
          className: element?.className, value: element?.value,
          composer: document.querySelector('.workspace-composer textarea')?.value,
        });
        if (window.workflowInputTrace.length > 120) window.workflowInputTrace.shift();
      }, true);
    }
  ` });
  await page.call("Page.navigate", { url: server.baseUrl });
  const js = (expression) => page.evaluate(expression);
  const text = () => js(`document.body.textContent`);
  const typeIn = async (selector, value) => {
    await js(`document.querySelector(${JSON.stringify(selector)}).focus()`);
    await page.call("Input.insertText", { text: value });
  };
  const composer = ".workspace-composer textarea";
  const disabled = (testId) => js(`document.querySelector('[data-testid="${testId}"]')?.disabled ?? null`);
  const stage = () => client.command("get_workflow_state", { conversationId: conv.id }).then((s) => s.stage);
  const runRequests = () => gateway.byTag("WF_RUN");

  await selectHistoryItem(page, "Plan chat");
  await until(() => js(`!!document.querySelector(${JSON.stringify(composer)})`), "The composer is ready");

  // Empty state: no approved plan, so `/workflow run` says so, sends nothing and opens Workflows.
  await typeIn(composer, "[[WF_RUN]] Tighten keyboard focus");
  await typeIn(composer, "\n/workflow run");
  await pressKey(page, "Enter", "Enter");
  await until(async () => (await text()).includes("This chat has no approved plan to run"), "The command explains there is no approved plan");
  await until(() => js(`!!document.querySelector('[data-testid="workflow-summary-input"]')`), "Workflows opens to review a plan");
  assert.equal(await js(`document.querySelector(${JSON.stringify(composer)}).value`), "[[WF_RUN]] Tighten keyboard focus\n");
  assert.equal(runRequests().length, 0, "nothing was sent to the model");

  // The chat draft becomes the plan summary; a step with a verify command is added and saved.
  await clickElement(page, '[data-testid="workflow-use-draft"]');
  await until(async () => (await js(`document.querySelector('[data-testid="workflow-summary-input"]').value`)) === "[[WF_RUN]] Tighten keyboard focus",
    "The summary takes the chat draft");
  await typeIn('[data-testid="workflow-step-title-input"]', "Restore focus on close");
  await typeIn('[data-testid="workflow-step-verify-input"]', "echo verify-marker");
  await clickElement(page, '[data-testid="workflow-step-add-button"]');
  await clickElement(page, '[data-testid="workflow-save-button"]');
  await until(async () => (await stage()) === "awaiting_approval", "Saving a plan with steps sends it to review");

  // Approve in the drawer, then run it: one run in the chat, held at the gateway.
  await until(() => js(`!!document.querySelector('[data-testid="workflow-plan-section"] [data-testid="workflow-approve-button"]')`), "The drawer offers approval");
  await clickElement(page, '[data-testid="workflow-plan-section"] [data-testid="workflow-approve-button"]');
  await until(async () => (await disabled("workflow-run-approved")) === false, "An approved plan can be run");
  await clickElement(page, '[data-testid="workflow-run-approved"]');
  await until(() => runRequests().length === 1, "The model receives the plan");
  const sent = runRequests()[0].lastUserText;
  assert.ok(sent.includes("Tighten keyboard focus") && sent.includes("\n\n1. Restore focus on close"), sent);
  assert.ok(!sent.includes("verify-marker"), "verification commands are not sent");
  await until(async () => (await text()).includes("The plan was sent to this chat"), "The drawer says the plan was sent");
  assert.equal(await stage(), "dispatched");
  await until(async () => (await disabled("workflow-review-again")) === null, "While the reply runs, the plan cannot be reviewed for another run");

  // Two runs at once are impossible: the server refuses the same revision again.
  const wf = await client.command("get_workflow_state", { conversationId: conv.id });
  await assert.rejects(client.command("run_approved_workflow", { conversationId: conv.id, expectedUpdatedAt: wf.updatedAt }));

  release();
  await until(async () => (await text()).includes("Plan step done."), "The reply lands in the chat");
  await until(async () => (await text()).includes("Plan step opens. Plan step done."),
    "the whole streamed reply shows, including text sent before the chat loaded its node");
  assert.equal((await text()).split("Plan step opens.").length - 1, 1, "the streamed text shows once, not twice");
  await until(() => js(`!!document.querySelector('[data-testid="workflow-review-again"]')`), "After the reply, the plan can be reviewed again");

  // Review again, approve, then start it from the composer with `/workflow run`.
  await clickElement(page, '[data-testid="workflow-review-again"]');
  await until(async () => (await stage()) === "awaiting_approval", "The plan is back in review");
  let stopIntercepting;
  if (deferApproval) {
    stopIntercepting = page.on("Fetch.requestPaused", (event) => {
      const command = event.request.postData ? JSON.parse(event.request.postData) : null;
      if (command?.cmd === "approve_workflow_plan" && !heldApproval) heldApproval = event;
      else page.call("Fetch.continueResponse", { requestId: event.requestId }).catch((error) => { interceptionError = error; });
    });
    await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Response" }] });
  }
  await clickElement(page, '[data-testid="workflow-plan-section"] [data-testid="workflow-approve-button"]');
  await until(async () => (await stage()) === "execute", "The plan is approved again");
  if (deferApproval) {
    await until(() => heldApproval, "The real successful approval response remains in Chromium's network stack");
    assert.equal(heldApproval.responseStatusCode, 200);
  }
  // Streamed straight away: the first text arrives before the chat has loaded the reply's node,
  // and the finished reply must still show all of it without a reload.
  gateway.on("WF_RUN", () => ({ chunks: ["Second pass opens.", " Second pass done."], chunkDelayMs: 1500 }));
  await js(`document.querySelector(${JSON.stringify(composer)}).focus()`);
  await pressKey(page, "Escape", "Escape");
  await typeIn(composer, "/workflow run");
  const commandsBeforeRun = commands.length;
  await pressKey(page, "Enter", "Enter");
  if (deferApproval) {
    // The command has read the actual approved plan while its approval response is still held.
    // Wait for that real response and a render before releasing approval; no product state is replaced.
    await until(() => commands.slice(commandsBeforeRun).some((request) => request.cmd === "get_workflow_state"
      && commands.some((event) => event.requestId === request.requestId && event.event === "finished")),
    "The composer command reads the plan before the approval response is delivered");
    await js("new Promise(requestAnimationFrame)");
    assert.equal(runRequests().length, 1, "approval is still in flight, so the second run has not started");
    await page.call("Fetch.continueResponse", { requestId: heldApproval.requestId });
    heldApproval = null;
    await page.call("Fetch.disable");
    stopIntercepting();
    assert.equal(interceptionError, undefined);
  }
  try {
    await until(() => runRequests().length === 2, "/workflow run starts the approved plan");
  } catch (error) {
    await recordWorkflowFailure(page, client, conv.id, error, {
      commands, errors, runRequests: runRequests().map(({ lastUserText }) => ({ lastUserText })),
    }).catch((diagnosticError) => console.error("Workflow evidence failed", diagnosticError));
    throw error;
  }
  await until(async () => (await text()).includes("Second pass done."), "The second reply lands in the chat");
  await until(async () => (await text()).includes("Second pass opens. Second pass done."),
    "the whole streamed reply shows, including text sent before the chat loaded its node");
  assert.equal((await text()).split("Second pass opens.").length - 1, 1, "the streamed text shows once, not twice");
  assert.equal(await js(`document.querySelector(${JSON.stringify(composer)}).value`), "[[WF_RUN]] Tighten keyboard focus\n",
    "the command leaves the rest of the draft");

  // Failure: an edit after approval needs a new review; the run button stays disabled and says why.
  await client.command("advance_workflow_stage", { conversationId: conv.id, stage: "awaiting_approval" });
  const reviewed = await client.command("get_workflow_state", { conversationId: conv.id });
  await client.command("approve_workflow_plan", { conversationId: conv.id, expectedUpdatedAt: reviewed.updatedAt });
  // Escape closed the drawer above; `/workflow` opens it again and it reads the stored plan.
  await typeIn(composer, "/workflow");
  await pressKey(page, "Enter", "Enter");
  try {
    await until(async () => (await disabled("workflow-run-approved")) === false, "The drawer shows the approved plan");
  } catch (error) {
    await recordWorkflowFailure(page, client, conv.id, error).catch((diagnosticError) => console.error("Workflow evidence failed", diagnosticError));
    throw error;
  }
  // PE10-WORKFLOW-DRAFT-01: hold a real refresh after the approved plan is visible.
  // Its delayed response must not reset edits made while it was in flight.
  const stopRefreshInterception = page.on("Fetch.requestPaused", (event) => {
    const command = event.request.postData ? JSON.parse(event.request.postData) : null;
    if (command?.cmd === "get_workflow_state" && !heldRefresh) heldRefresh = event;
    else page.call("Fetch.continueResponse", { requestId: event.requestId }).catch((error) => { interceptionError = error; });
  });
  await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Response" }] });
  await clickElement(page, '[data-testid="workflow-plan-section"] > div:first-child button');
  await until(() => heldRefresh, "the actual workflow refresh is held at the response boundary");
  assert.equal(heldRefresh.responseStatusCode, 200);
  await typeIn('[data-testid="workflow-summary-input"]', " and tab order");
  await until(async () => (await text()).includes("You changed the plan. Save it and approve it again"), "An unsaved edit blocks the run with a reason");
  assert.equal(await disabled("workflow-run-approved"), true);
  const refreshNetworkId = heldRefresh.networkId;
  await page.call("Fetch.continueResponse", { requestId: heldRefresh.requestId });
  heldRefresh = null;
  await page.call("Fetch.disable");
  stopRefreshInterception();
  await until(() => commands.some((command) => command.requestId === refreshNetworkId && command.event === "finished"), "the held refresh has completed");
  await js("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))");
  assert.equal(interceptionError, undefined);
  try {
    assert.ok((await js('document.querySelector(\'[data-testid="workflow-summary-input"]\').value')).endsWith(" and tab order"), "a late refresh cannot erase unsaved plan edits");
    await clickElement(page, '[data-testid="workflow-save-button"]');
    await until(async () => (await stage()) === "awaiting_approval", "Saving the edit sends the plan back to review");
  } catch (error) {
    await recordWorkflowFailure(page, client, conv.id, error, { commands, errors }).catch((diagnosticError) => console.error("Workflow save evidence failed", diagnosticError));
    throw error;
  }
  assert.equal(runRequests().length, 2, "no extra run was started");
  const savedSummary = await js('document.querySelector(\'[data-testid="workflow-summary-input"]\').value');
  const stopSaveInterception = page.on("Fetch.requestPaused", (event) => {
    const command = event.request.postData ? JSON.parse(event.request.postData) : null;
    if (command?.cmd === "save_workflow_plan" && !heldSave) heldSave = event;
    else page.call("Fetch.continueResponse", { requestId: event.requestId }).catch((error) => { interceptionError = error; });
  });
  await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Response" }] });
  await typeIn('[data-testid="workflow-summary-input"]', " pending save");
  await clickElement(page, '[data-testid="workflow-save-button"]');
  await until(() => heldSave, "the actual save response is held");
  assert.equal(heldSave.responseStatusCode, 200);
  await js('document.querySelector(\'[data-testid="workflow-summary-input"]\').select()');
  await page.call("Input.insertText", { text: savedSummary });
  const saveCommandCount = commands.filter((command) => command.cmd === "get_workflow_state").length;
  await page.call("Fetch.continueResponse", { requestId: heldSave.requestId });
  heldSave = null;
  await page.call("Fetch.disable");
  stopSaveInterception();
  await until(() => {
    const refresh = commands.filter((command) => command.cmd === "get_workflow_state")[saveCommandCount];
    return refresh && commands.some((command) => command.requestId === refresh.requestId && command.event === "finished");
  }, "saving reads back the committed plan");
  await js("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))");
  assert.equal((await client.command("get_workflow_state", { conversationId: conv.id })).summary, `${savedSummary} pending save`);
  assert.equal(await js('document.querySelector(\'[data-testid="workflow-summary-input"]\').value'), savedSummary,
    "an edit back to the old value during save must survive the save readback");
  assert.equal(await disabled("workflow-save-button"), false, "the reverted draft still needs saving against the committed plan");
  assert.equal(interceptionError, undefined);
  await clickElement(page, '[data-testid="workflow-save-button"]');
  await until(async () => (await client.command("get_workflow_state", { conversationId: conv.id })).summary === savedSummary,
    "the latest local draft is saved");
  await until(async () => (await disabled("workflow-save-button")) === false, "the save readback settles");
  await typeIn('[data-testid="workflow-summary-input"]', " local edit");
  const remotePlan = await client.command("get_workflow_state", { conversationId: conv.id });
  remotePlan.steps.push({ ...remotePlan.steps[0], id: "remote-step", title: "Another window added this step" });
  await client.command("save_workflow_plan", { state: remotePlan });
  await clickElement(page, '[data-testid="workflow-plan-section"] > div:first-child button');
  await until(() => js('!!document.querySelector(\'[data-testid="workflow-draft-conflict"]\')'), "a newer revision is shown as a conflict");
  assert.equal(await js('document.querySelector(\'[data-testid="workflow-summary-input"]\').value'), `${savedSummary} local edit`);
  assert.equal(await disabled("workflow-save-button"), true, "the old steps cannot overwrite the remote addition");
  await clickElement(page, '[data-testid="workflow-load-latest"]');
  await until(async () => (await text()).includes("Another window added this step"), "explicitly loading the latest plan includes its new step");
  assert.equal(await js('document.querySelector(\'[data-testid="workflow-summary-input"]\').value'), savedSummary);
  assert.equal(await disabled("workflow-save-button"), false);
  assert.deepEqual(errors, []);
}

test("[CREAO-12] in the running app an approved plan runs once in its chat, edits need a new review, and /workflow run starts it",
  { timeout: 300_000 }, (t) => runWorkflowUi(t));

test("[P9-WORKFLOW-RUN-WAIT] a composer run entered while the real approval response is pending runs once after it settles",
  { timeout: 300_000 }, (t) => runWorkflowUi(t, true));

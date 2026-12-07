// 职责：在真实 Chromium 与服务端验证审批、计划和抽屉动画，以及审批快照与实时事件的交错。
// 边界与依赖：复用生产构建、真实终端/工作流和隔离浏览器；仅控制真实 HTTP 响应的交付顺序。
// 核心不变量：真实点击和命中测试不可替代；旧快照不能删除新请求或复活已解决请求。
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";

async function until(check, description, timeout = 15000) {
  const deadline = Date.now() + timeout;
  do {
    const result = await check();
    if (result) return result;
    await delay(20);
  } while (Date.now() < deadline);
  assert.fail(description);
}

/** One real app session: built dist, server, gateway stand-in, client and browser page. */
async function withApp(t, run, prepare) {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-motion-app-"));
  const gateway = await createGateway();
  let server, client, browser;
  let bodyError;
  try {
    const distDir = await ensureTestDistDir(path.join(dir, "dist"));
    server = await startServer({
      binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port,
    });
    client = await connect(server, gateway.baseUrl);
    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => {
      errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text);
    });
    await page.call("Runtime.enable");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    await page.call("Emulation.setEmulatedMedia", {
      features: [{ name: "prefers-reduced-motion", value: "no-preference" }],
    });
    const prepared = await prepare?.({ page, client, dir });
    await page.call("Page.navigate", { url: server.baseUrl });
    await until(() => page.evaluate("!!document.querySelector('header button')"), "the app must load and sign in");
    const pointOf = (expression) => page.evaluate(`(async () => {
      const el = ${expression};
      if (!el || !el.checkVisibility()) return null;
      const first = el.getBoundingClientRect();
      await new Promise(requestAnimationFrame);
      await new Promise(requestAnimationFrame);
      if (!el.isConnected) return null;
      const r = el.getBoundingClientRect(), x = r.x + r.width / 2, y = r.y + r.height / 2;
      if (Math.abs(r.x - first.x) + Math.abs(r.y - first.y) > 0.2) return null;
      return el.contains(document.elementFromPoint(x, y)) ? { x, y } : null;
    })()`);
    const clickAt = async (point) => {
      await page.call("Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
      for (const type of ["mousePressed", "mouseReleased"]) {
        await page.call("Input.dispatchMouseEvent", { type, button: "left", clickCount: 1, ...point });
      }
    };
    const key = async (value, code, keyCode) => {
      for (const type of ["keyDown", "keyUp"]) {
        await page.call("Input.dispatchKeyEvent", { type, key: value, code, windowsVirtualKeyCode: keyCode });
      }
    };
    await run({ page, client, server, gateway, dir, pointOf, clickAt, key, prepared });
    assert.deepEqual(errors, [], "the app must not throw");
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => server?.stop(),
      () => gateway.close?.(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
}

/**
 * Holds every /api/command request whose command is `cmd` until the test releases it, so the
 * moment between the click and the server's answer can be observed. Other commands pass.
 */
async function holdCommand(page, cmd) {
  const held = [];
  const stop = page.on("Fetch.requestPaused", ({ requestId, request }) => {
    const body = request.postData ? JSON.parse(request.postData) : null;
    if (body?.cmd === cmd) held.push(requestId);
    else void page.call("Fetch.continueRequest", { requestId });
  });
  await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Request" }] });
  return {
    held,
    release: (requestId) => page.call("Fetch.continueRequest", { requestId }),
    fail: (requestId) => page.call("Fetch.failRequest", { requestId, errorReason: "ConnectionRefused" }),
    async stop() {
      stop();
      await page.call("Fetch.disable");
    },
  };
}

const CARD = `document.querySelector('[role=alertdialog]')`;
const cardButton = (label) =>
  `[...(${CARD}?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === ${JSON.stringify(label)})`;

async function holdInitialAskSnapshot(page) {
  let held;
  const stop = page.on("Fetch.requestPaused", ({ requestId, request }) => {
    const body = request.postData ? JSON.parse(request.postData) : null;
    if (body?.cmd === "list_pending_asks" && !held) {
      held = { requestId, response: page.call("Fetch.getResponseBody", { requestId }) };
    } else void page.call("Fetch.continueRequest", { requestId });
  });
  await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Response" }] });
  return {
    async captured() {
      await until(() => held, "the server must finish the initial approval snapshot");
      const response = await held.response;
      return JSON.parse(response.base64Encoded ? Buffer.from(response.body, "base64").toString() : response.body);
    },
    async release() {
      await page.call("Fetch.continueRequest", { requestId: held.requestId });
      stop();
      await page.call("Fetch.disable");
    },
  };
}

for (const mixed of [false, true]) {
  test(`[P9-ASK-SNAPSHOT] a late ${mixed ? "mixed" : "empty"} snapshot preserves live approvals without resurrecting resolved requests`, { timeout: 240_000 }, async (t) => {
    await withApp(t, async ({ page, client, pointOf, clickAt, prepared }) => {
      const { start, seeded, snapshot } = prepared;
      const captured = await snapshot.captured();
      assert.deepEqual(captured.map((ask) => ask.requestId).sort(), seeded.map((entry) => entry.ask.requestId).sort());
      assert.equal(await page.evaluate(`document.querySelectorAll('[role=alertdialog]').length`), 0,
        "pre-existing requests have not yet hydrated into the browser");
      const current = await start("snapshot-new");
      await until(() => page.evaluate(`${CARD}?.textContent.includes("printf snapshot-new")`), "the SSE request must appear before the snapshot returns");
      if (mixed) {
        await client.command("resolve_ask", { requestId: seeded[0].ask.requestId, approved: false, note: null, decision: { decision: "deny" } });
        await seeded[0].execution.then(() => undefined, () => undefined);
      }
      await snapshot.release();
      await until(() => page.evaluate("!!document.querySelector('textarea')"), "initial hydration must finish");
      const remaining = mixed ? [seeded[1], current] : [current];
      assert.deepEqual((await client.command("list_pending_asks")).map((ask) => ask.requestId).sort(), remaining.map((entry) => entry.ask.requestId).sort());
      while (remaining.length) {
        const point = await until(() => pointOf(cardButton("Approve once")), "the current approval must remain reachable after the old snapshot");
        const text = await page.evaluate(`${CARD}.textContent`);
        assert.ok(!text.includes("printf snapshot-resolved"), "an answered request cannot be resurrected");
        const index = remaining.findIndex((entry) => text.includes(`printf ${entry.name}`));
        assert.notEqual(index, -1, text);
        const [entry] = remaining.splice(index, 1);
        await clickAt(point);
        assert.equal((await entry.execution).exitCode, 0);
      }
      await until(async () => (await client.command("list_pending_asks")).length === 0, "all actual requests must finish");
      await until(() => page.evaluate(`!${CARD}`), "the last answered card must leave");
    }, async ({ page, client, dir }) => {
      const cwd = makeWorkspace(dir, "snapshot-workspace", { "note.txt": "snapshot\n" });
      const conversation = await client.command("create_conversation", { title: "Approval snapshot", skillId: null });
      await client.command("set_conversation_permission", { conversationId: conversation.id, mode: "collaborate" });
      await client.command("bind_workspace", { conversationId: conversation.id, workspaceRoot: cwd });
      const start = async (name) => {
        const execution = client.command("execute_terminal_command", {
          req: { execId: name, conversationId: conversation.id, command: `printf ${name}`, timeoutSecs: 10 },
        });
        execution.catch(() => undefined);
        const event = await client.waitFor((event) => event.event === "ask:required" && event.payload.summary.includes(`printf ${name}`), 5000);
        return { name, execution, ask: event.payload };
      };
      const seeded = mixed ? [await start("snapshot-resolved"), await start("snapshot-older")] : [];
      return { start, seeded, snapshot: await holdInitialAskSnapshot(page) };
    });
  });
}

test("[MOTION-01] in the real app an answered approval exits inert while the answer is in flight, cannot be answered twice, and comes back if the answer fails", { timeout: 240_000 }, async (t) => {
  await withApp(t, async ({ page, client, dir, pointOf, clickAt }) => {
    const conversation = await client.command("create_conversation", { title: "Motion approvals", activeModel: BENCH_MODEL, skillId: null });
    await client.command("set_conversation_permission", { conversationId: conversation.id, mode: "collaborate" });
    const cwd = makeWorkspace(dir, "workspace", { "note.txt": "motion\n" });
    await client.command("bind_workspace", { conversationId: conversation.id, workspaceRoot: cwd });
    const runCommand = (execId, command) => {
      const execution = client.command("execute_terminal_command", {
        req: { execId, conversationId: conversation.id, command, timeoutSecs: 10 },
      });
      // Observed later; a failing assertion stops the server first and must stay the reported cause.
      execution.catch(() => undefined);
      return execution;
    };

    // Success: the answer is sent on the click and the card leaves at once, inert.
    const first = runCommand("motion-approve", "printf motion-approved");
    await until(() => page.evaluate(`${CARD}?.textContent.includes("printf motion-approved")`), "the real approval request must show");
    const gate = await holdCommand(page, "resolve_ask");
    const approve = await until(() => pointOf(cardButton("Approve once")), "Approve once must be reachable");
    await clickAt(approve);
    await until(() => gate.held.length === 1, "the answer must be sent on the click", 2000);
    assert.equal(
      await page.evaluate(`${CARD}?.hasAttribute("inert") === true && ${CARD}.textContent.includes("printf motion-approved")`),
      true,
      "while the answer is in flight the answered card stays on screen, inert, playing its exit",
    );
    await clickAt(approve);
    await delay(300);
    assert.equal(gate.held.length, 1, "the exiting card cannot be answered twice");

    // A new request arriving while the answered one is still in flight replaces the exiting card at once.
    const second = runCommand("motion-retry", "printf motion-retried");
    await until(() => page.evaluate(`${CARD}?.textContent.includes("printf motion-retried") && !${CARD}.hasAttribute("inert")`),
      "the new request must replace the exiting card, live");
    await gate.release(gate.held[0]);
    const done = await first;
    assert.equal(done.exitCode ?? 0, 0);
    await delay(400);
    assert.equal(await page.evaluate(`${CARD}?.textContent.includes("printf motion-retried") && !${CARD}.hasAttribute("inert")`), true,
      "the new request stays after the first answer lands");

    // Failure: when the answer cannot be delivered, the request comes back, live, with the error.
    const point = await until(() => pointOf(cardButton("Approve once")), "Approve once must be reachable again");
    await clickAt(point);
    await until(() => gate.held.length === 2, "the second answer must be sent on the click", 2000);
    await gate.fail(gate.held[1]);
    await until(
      () => page.evaluate(`${CARD}?.textContent.includes("printf motion-retried") && !${CARD}.hasAttribute("inert")`),
      "a failed answer must bring the request back, answerable",
      3000,
    );
    await until(() => page.evaluate(`[...document.querySelectorAll('[role=alert]')].some((el) => el.checkVisibility() && el.textContent.trim().length > 0)`),
      "the failure must be reported to the user as an error");
    assert.equal((await client.command("list_pending_asks")).length, 1, "the server still waits for an answer");
    await clickAt(await until(() => pointOf(cardButton("Decline")), "Decline must be reachable"));
    await until(() => gate.held.length === 3, "the retry is sent", 2000);
    await gate.release(gate.held[2]);
    await gate.stop();
    await second.then(() => undefined, () => undefined);
    await until(async () => (await client.command("list_pending_asks")).length === 0, "the retried answer reaches the server");
    await until(() => page.evaluate(`!${CARD}`), "the declined card unmounts after its exit", 3000);
  });
});

test("[MOTION-01] in the real app the inline plan approval card is busy while approving and then exits inert", { timeout: 240_000 }, async (t) => {
  await withApp(t, async ({ page, client, gateway, pointOf, clickAt }) => {
    const conversation = await client.command("create_conversation", { title: "Motion plan", activeModel: BENCH_MODEL, skillId: null });
    // A plan follows a real exchange with the model.
    gateway.on("motion-plan", { chunks: ["Here is the plan."] });
    const sent = await client.command("send_message", { req: {
      conversationId: conversation.id, parentId: null, content: "[[motion-plan]] Plan the motion check", model: null,
      skillId: null, attachments: [], enableThinking: false, enableBrowser: false,
    } });
    await client.waitTerminal(sent.runId, 30_000);
    const existing = await client.command("get_workflow_state", { conversationId: conversation.id });
    await client.command("save_workflow_plan", {
      state: {
        ...existing,
        conversationId: conversation.id,
        summary: "Motion plan summary",
        steps: [{ id: "s1", title: "Check the motion", done: false }],
      },
    });
    await client.command("advance_workflow_stage", { conversationId: conversation.id, stage: "awaiting_approval" });
    await page.call("Page.reload");
    const historyItem = await until(() => pointOf(`[...document.querySelectorAll('aside span')].find((s) => !s.childElementCount && s.textContent.trim() === "Motion plan")`),
      "the conversation must be listed");
    await clickAt(historyItem);
    const SLOT = `document.querySelector('[data-testid=chat-workflow-plan-slot]')`;
    const APPROVE = `${SLOT}?.querySelector('[data-testid=workflow-approve-button]')`;
    await until(() => page.evaluate(`${SLOT}?.textContent.includes("Motion plan summary")`), "the real plan card must show");

    const gate = await holdCommand(page, "approve_workflow_plan");
    const point = await until(() => pointOf(APPROVE), "Approve must be reachable");
    await clickAt(point);
    await until(() => gate.held.length === 1, "the approval must be sent on the click", 2000);
    assert.equal(await page.evaluate(`${APPROVE}?.disabled === true`), true, "the card is busy while the approval is in flight");
    await clickAt(point);
    await delay(300);
    assert.equal(gate.held.length, 1, "a busy plan card cannot be approved twice");
    await gate.release(gate.held[0]);
    await gate.stop();
    await until(() => page.evaluate(`${SLOT}?.hasAttribute("inert") === true && ${SLOT}.textContent.includes("Motion plan summary")`),
      "the approved card stays on screen, inert, while it exits", 2000);
    await until(() => page.evaluate(`!${SLOT}`), "the slot unmounts after its exit", 3000);
    const workflow = await client.command("get_workflow_state", { conversationId: conversation.id });
    assert.notEqual(workflow.stage, "awaiting_approval");
  });
});

const drawerNamed = (title) => `document.querySelector('[role=dialog][aria-label=${JSON.stringify(title)}]')`;
const slidIn = (drawer) =>
  `(() => { const d = ${drawer}; return !!d && !d.hasAttribute("inert") && new DOMMatrix(getComputedStyle(d).transform).m41 === 0; })()`;

test("[MOTION-01] in the real app a drawer returns focus to what opened it, is inert while exiting, and reopens mid-exit", { timeout: 240_000 }, async (t) => {
  await withApp(t, async ({ page, pointOf, clickAt, key }) => {
    const escape = () => key("Escape", "Escape", 27);

    // Opened from a button that stays on screen: Settings, in the sidebar's bottom row (CREAO-UI-01).
    const SETTINGS = drawerNamed("Settings");
    const TOGGLE = `document.querySelector('aside button[aria-label="Toggle settings"]')`;
    const toggle = await until(() => pointOf(TOGGLE), "the settings button must be reachable");
    for (let i = 0; i < 3; i += 1) {
      await clickAt(toggle);
      await until(() => page.evaluate(slidIn(SETTINGS)), `cycle ${i}: the settings drawer slides in`);
      await until(() => page.evaluate(`${SETTINGS}?.contains(document.activeElement)`), `cycle ${i}: focus moves into the drawer`);
      await escape();
      await until(() => page.evaluate(`document.activeElement === ${TOGGLE}`), `cycle ${i}: focus returns to the settings button`, 150);
      assert.equal(await page.evaluate(`${SETTINGS}?.hasAttribute("inert") === true`), true,
        `cycle ${i}: focus is back before the exit ends, and the exiting drawer is inert`);
      await until(() => page.evaluate(`!${SETTINGS}`), `cycle ${i}: the drawer unmounts after its exit`, 2000);
    }

    // Reopening during the exit slides the same drawer back in.
    await clickAt(toggle);
    await until(() => page.evaluate(slidIn(SETTINGS)), "the settings drawer slides in");
    await escape();
    await delay(60);
    assert.equal(await page.evaluate(`${SETTINGS}?.hasAttribute("inert") === true`), true, "the drawer is still exiting");
    await clickAt(toggle);
    await until(() => page.evaluate(slidIn(SETTINGS)), "reopening mid-exit slides the drawer back in, live", 1000);
    await escape();
    await until(() => page.evaluate(`document.activeElement === ${TOGGLE}`), "focus returns after the reopened drawer closes", 150);
    await until(() => page.evaluate(`!${SETTINGS}`), "the drawer unmounts after its exit", 2000);

    // Opened from a standalone sidebar row: focus returns to that row, and reopening mid-exit works.
    const MEMORY = drawerNamed("Memory Palaces");
    const MEMORY_ENTRY = `document.querySelector('aside [data-tool-entry=memory]')`;
    await clickAt(await until(() => pointOf(MEMORY_ENTRY), "the memory entry must be reachable"));
    await until(() => page.evaluate(slidIn(MEMORY)), "the memory drawer slides in");
    await until(() => page.evaluate(`${MEMORY}?.contains(document.activeElement)`), "focus moves into the memory drawer");
    await escape();
    await until(() => page.evaluate(`document.activeElement === ${MEMORY_ENTRY}`),
      "focus returns to the memory entry", 150);
    assert.equal(await page.evaluate(`${MEMORY}?.hasAttribute("inert") === true`), true,
      "the exiting memory drawer is inert");
    await until(() => page.evaluate(`!${MEMORY}`), "the memory drawer unmounts after its exit", 2000);

    // Reopening during the exit slides the same memory drawer back in.
    await clickAt(await until(() => pointOf(MEMORY_ENTRY), "the memory entry must be reachable again"));
    await until(() => page.evaluate(slidIn(MEMORY)), "the memory drawer slides in again");
    await escape();
    await delay(60);
    assert.equal(await page.evaluate(`${MEMORY}?.hasAttribute("inert") === true`), true, "the memory drawer is still exiting");
    await clickAt(await until(() => pointOf(MEMORY_ENTRY), "the memory entry remains reachable while exiting"));
    await until(() => page.evaluate(slidIn(MEMORY)), "reopening mid-exit slides the memory drawer back in, live", 1000);
    await escape();
    await until(() => page.evaluate(`document.activeElement === ${MEMORY_ENTRY}`),
      "focus returns after the reopened memory drawer closes", 150);
    await until(() => page.evaluate(`!${MEMORY}`), "the memory drawer unmounts after its final exit", 2000);
  });
});

test("[MOTION-01] a nested ConfirmDeleteModal inside Settings Rules closes only itself on Escape", { timeout: 240_000 }, async (t) => {
  await withApp(t, async ({ page, pointOf, clickAt, key }) => {
    const MODAL = `document.querySelector('[data-testid=settings-modal]')`;
    const reveal = async (expression, description) => {
      await page.evaluate(`(() => { const el = ${expression}; el?.scrollIntoView({ block: "center" }); })()`);
      await delay(50);
      return until(() => pointOf(expression), description);
    };
    const click = async (expression, description) => {
      await clickAt(await reveal(expression, description));
    };
    const type = async (expression, value, description) => {
      await click(expression, description);
      await page.call("Input.insertText", { text: value });
      await until(() => page.evaluate(`${expression}.value === ${JSON.stringify(value)}`), `${description} accepts text`);
    };

    await click(`document.querySelector('[data-tool-entry=settings]')`, "the Settings entry");
    await until(() => page.evaluate(`!!${MODAL}`), "Settings opens");
    await click(`document.querySelector('[data-testid=settings-nav-rules]')`, "the Rules category");

    const nameInput = `document.querySelector('[data-testid=settings-modal] input[placeholder="Rule name"]')`;
    const patternInput = `document.querySelector('[data-testid=settings-modal] input[placeholder^="Pattern or regex"]')`;
    await until(() => page.evaluate(`!!${nameInput} && !!${patternInput}`), "the Rules editor loads");
    const stamp = Date.now();
    const name = `E2E nested delete ${stamp}`;
    await type(nameInput, name, "the rule name");
    await type(patternInput, `e2e-nested-${stamp}`, "the rule pattern");
    const addRule = `[...document.querySelectorAll('[data-testid=settings-modal] button')].find((b) => b.textContent.trim() === "Add Rule")`;
    await until(() => page.evaluate(`${addRule}?.disabled === false`), "Add Rule is ready");
    await click(addRule, "Add Rule");

    const row = `[...document.querySelectorAll('[data-testid=settings-modal] li')].find((li) => li.textContent.includes(${JSON.stringify(name)}))`;
    await until(() => page.evaluate(`!!${row}`), "the saved rule row appears");
    await click(`(${row})?.querySelector('button')`, "the rule delete button");
    await until(() => page.evaluate(`document.querySelectorAll('[role=dialog]').length === 2`),
      "Settings and the delete confirmation are both open");

    const dialogs = await page.evaluate(`[...document.querySelectorAll('[role=dialog]')].map((d) => d.getAttribute("aria-label"))`);
    assert.equal(dialogs.length, 2, `expected the Settings and delete dialogs, got ${JSON.stringify(dialogs)}`);
    assert.ok(dialogs.includes("Settings"), "the outer Settings dialog is open");
    assert.ok(dialogs.includes("Delete"), "the inner delete confirmation is open");

    await key("Escape", "Escape", 27);
    await until(() => page.evaluate(`document.querySelectorAll('[role=dialog]').length === 1`),
      "only the inner delete confirmation closes");
    const stillOpen = await page.evaluate(`(() => {
      const modal = document.querySelector('[data-testid=settings-modal]');
      const dialog = modal?.closest('[role=dialog]');
      return !!modal && !!dialog && !dialog.hasAttribute("inert") && !dialog.hasAttribute("aria-hidden") && dialog.getClientRects().length > 0;
    })()`);
    assert.equal(stillOpen, true, "the outer Settings modal remains visible and is not exiting");

    await key("Escape", "Escape", 27);
    await until(() => page.evaluate(`!document.querySelector('[data-testid=settings-modal]')`), "Settings closes");
  });
});

test("[CREAO-UI-01c] in the real app the draft area fits its text again after the window widens", { timeout: 240_000 }, async (t) => {
  await withApp(t, async ({ page }) => {
    const draft = `document.querySelector('.workspace-composer textarea')`;
    const metrics = (width) => page.call("Emulation.setDeviceMetricsOverride", {
      width, height: 900, deviceScaleFactor: 1, mobile: false,
    });
    await metrics(280);
    await page.call("Page.reload");
    await until(() => page.evaluate(`!!${draft}`), "the home draft area must render at 280px");
    await page.evaluate(`${draft}.focus()`);
    await page.call("Input.insertText", { text: "A draft long enough to wrap in the narrow editor and fit on one line in the wide editor." });
    await until(() => page.evaluate(`${draft}.getBoundingClientRect().height > 60`), "the narrow draft wraps across lines");
    const narrow = await page.evaluate(`${draft}.getBoundingClientRect().height`);
    await metrics(1440);
    const fitted = await until(() => page.evaluate(`(() => {
      const el = ${draft};
      const shown = el.getBoundingClientRect().height;
      const before = el.style.height;
      el.style.height = "auto";
      const natural = Math.min(el.scrollHeight, 192);
      el.style.height = before;
      return shown <= natural + 1 ? { shown, natural } : null;
    })()`), "after widening, the draft area must shrink to what its text needs instead of keeping the narrow height");
    assert.ok(narrow > fitted.shown, `the narrow layout wrapped the draft (${narrow}px) and the wide one fits it (${fitted.shown}px)`);
  });
});

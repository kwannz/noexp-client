import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, startTestChromium } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";

async function until(check, description, timeout = 15000) {
  const deadline = Date.now() + timeout;
  do {
    const result = await check();
    if (result) return result;
    await delay(50);
  } while (Date.now() < deadline);
  assert.fail(description);
}

/**
 * Starts a real server and an isolated Chromium on the built app, opens `parent`, and hands the
 * test the page and helpers. Returns false when no test Chromium is available.
 */
async function withApp(t, prefix, body) {
  const executable = chromiumExecutable();
  if (!executable) { t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN"); return; }
  const dir = await mkdtemp(path.join(tmpdir(), prefix));
  const gateway = await createGateway();
  let server, client, browser;
  let bodyError;
  try {
    const distDir = await ensureTestDistDir(path.join(dir, "dist"));
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port });
    client = await connect(server, gateway.baseUrl);
    const parent = await client.command("create_conversation", { title: "Reload drafts", activeModel: BENCH_MODEL });
    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    const textIn = (scope) => page.evaluate(`document.querySelector(${JSON.stringify(scope + " textarea")})?.value ?? null`);
    const clickButton = async (scope, label) => {
      const point = await until(() => page.evaluate(`(() => {
        const el = [...(document.querySelector(${JSON.stringify(scope)})?.querySelectorAll("button") ?? [])]
          .find((b) => b.checkVisibility() && !b.disabled && (b.textContent.trim() === ${JSON.stringify(label)} || b.getAttribute("aria-label") === ${JSON.stringify(label)}));
        if (!el) return null;
        el.scrollIntoView({ block: "nearest" });
        const rect = el.getBoundingClientRect();
        return { x: rect.left + rect.width / 2, y: rect.top + rect.height / 2 };
      })()`), `The ${label} action should be visible in ${scope}`);
      for (const type of ["mousePressed", "mouseReleased"]) {
        await page.call("Input.dispatchMouseEvent", { type, button: "left", clickCount: 1, ...point });
      }
    };
    const type = async (scope, content) => {
      await until(() => page.evaluate(`(() => {
        const input = document.querySelector(${JSON.stringify(scope + " textarea")});
        if (!input?.checkVisibility()) return false; input.focus(); input.select(); return true;
      })()`), "The target composer must be visible");
      await page.call("Input.insertText", { text: content });
      assert.equal(await textIn(scope), content);
    };
    const ready = () => until(() => page.evaluate('[...document.querySelectorAll("main button")].some((b) => b.textContent.trim() === "Open a side chat" && !b.disabled)'), "The parent should load");
    const stored = async (id) => (await client.command("get_conversation_tree", { conversationId: id })).draft;
    await page.call("Page.navigate", { url: server.baseUrl });
    await ready();
    await body({ page, client, parent, textIn, clickButton, type, ready, stored });
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => client?.close(),
      () => browser?.stop(),
      () => server?.stop(),
      () => gateway.close(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
}

/** Holds the page's next draft save at the browser until `release()`; every other command passes. */
async function holdNextDraftSave(page) {
  const paused = [];
  let held = null;
  page.on("Fetch.requestPaused", (event) => {
    if (!held && event.request.postData?.includes('"save_conversation_draft"')) {
      held = event.requestId;
      return;
    }
    paused.push(page.call("Fetch.continueRequest", { requestId: event.requestId }).catch(() => {}));
  });
  await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Request" }] });
  return {
    held: () => held,
    release: () => page.call("Fetch.continueRequest", { requestId: held }),
  };
}

/** Every draft save the page completes, in the order the server answered, as `{ text, revision }`. */
async function recordDraftSaves(page) {
  const bodies = new Map();
  const saves = [];
  page.on("Network.requestWillBeSent", (event) => {
    const body = event.request.postData;
    if (body?.includes('"save_conversation_draft"')) bodies.set(event.requestId, JSON.parse(body).args.text);
  });
  page.on("Network.responseReceived", (event) => {
    if (bodies.has(event.requestId)) saves.push({ requestId: event.requestId, status: event.response.status });
  });
  await page.call("Network.enable");
  return async () => {
    const done = [];
    for (const save of saves.filter((entry) => entry.status === 200)) {
      const { body } = await page.call("Network.getResponseBody", { requestId: save.requestId });
      done.push(JSON.parse(body));
    }
    return done;
  };
}

// A full-page reload runs neither the typing-pause timer nor React's unmount cleanup, so the
// composer must hand its unsent text to the server while the page is being hidden.
test("[SIDE-01] a full-page reload right after typing keeps the parent and side unsent text", async (t) => {
  await withApp(t, "noexp-side-reload-", async ({ page, client, parent, textIn, clickButton, type, ready, stored }) => {
    const wide = "main", side = 'section[aria-label="Side chat"]';
    await clickButton(wide, "Open a side chat");
    const child = await until(async () => (await client.command("list_conversations", { query: null }))
      .find((c) => c.parentConversationId === parent.id), "Opening the side chat should create its persisted child");
    await until(() => page.evaluate(`document.querySelector(${JSON.stringify(side + " textarea")})?.checkVisibility()`), "The side composer should be visible");

    await type(side, "Side text typed just before reload");
    await type(wide, "Parent text typed just before reload");
    const typedAt = Date.now();
    await page.call("Page.reload", {});
    assert.ok(Date.now() - typedAt < 100, "The reload must start inside the typing pause");

    // The server has both texts before the reloaded page has read anything back.
    await until(async () => (await stored(parent.id)).text === "Parent text typed just before reload"
      && (await stored(child.id)).text === "Side text typed just before reload",
    "The unloading page must deliver both unsent drafts to the server", 5000);
    await ready();
    await until(async () => await textIn(wide) === "Parent text typed just before reload", "The parent composer must show its unsent text after reload");
    await clickButton(wide, "Open a side chat");
    await until(async () => await textIn(side) === "Side text typed just before reload", "The side composer must show its unsent text after reload");
  });
});

// The page-hide save must wait for the save already on the wire: sent alongside it, the older
// save's conflict retry lands last and puts the older text back on top of the newer one.
test("[SIDE-01] a page-hide save waits for the save on the wire so the newer text is stored last", async (t) => {
  await withApp(t, "noexp-side-flush-order-", async ({ page, parent, textIn, type, stored }) => {
    const saves = await recordDraftSaves(page);
    const gate = await holdNextDraftSave(page);
    await type("main", "Older text");
    await until(() => gate.held(), "The typing-pause save should go out and be held on the wire");
    await type("main", "Newer text");
    // The page is hidden before the next typing pause ends, while the older save is still on the wire.
    await page.evaluate('window.dispatchEvent(new PageTransitionEvent("pagehide", { persisted: false }))');
    await delay(300);
    await gate.release();

    await until(async () => (await stored(parent.id)).text === "Newer text", "The newer text must be stored");
    await delay(1000);
    const history = await saves();
    const newest = history.findIndex((save) => save.text === "Newer text");
    assert.ok(newest >= 0, "The newer text must be saved");
    assert.deepEqual(history.slice(newest).map((save) => save.text), ["Newer text"],
      `Nothing may be stored on top of the newer text; saves were ${JSON.stringify(history)}`);
    assert.deepEqual(await stored(parent.id), history.at(-1));
    assert.equal(await textIn("main"), "Newer text");
  });
});

// Browsers cap a keepalive request body at 64 KiB, so a longer draft cannot be handed over as the
// page closes. It is saved through the regular request instead, and when that does not reach the
// server before the page goes away, the reloaded page says so rather than losing it silently.
test("[SIDE-01] a draft longer than the keepalive limit is not lost silently on reload", async (t) => {
  await withApp(t, "noexp-side-long-draft-", async ({ page, parent, textIn, type, ready, stored }) => {
    const long = "x".repeat(70 * 1024);
    await holdNextDraftSave(page);
    await type("main", long);
    const typedAt = Date.now();
    await page.call("Page.reload", {});
    assert.ok(Date.now() - typedAt < 100, "The reload must start inside the typing pause");
    await ready();
    const notice = "The last changes to this draft were not saved before the page closed.";
    const outcome = await until(async () => {
      if ((await stored(parent.id)).text === long && await textIn("main") === long) return "saved";
      if (await page.evaluate(`document.body.innerText.includes(${JSON.stringify(notice)})`)) return "reported";
      return null;
    }, "A long draft must either reach the server or be reported as not saved", 8000);
    // The regular save never reaches the server: the unloading page either cancels it before it is
    // dispatched or, when it reaches the network first, the gate holds it until the reload drops it.
    // Which of the two happens is the browser's unload timing, so the test does not depend on it.
    // A keepalive save would have cleared the notice, so "reported" also shows the long draft was
    // not handed over as a keepalive request.
    assert.equal(outcome, "reported");
    assert.deepEqual(await stored(parent.id), { text: "", revision: 0 });
  });
});

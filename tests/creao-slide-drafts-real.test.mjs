// CREAO-05: slide deck drafts leave this device with the chat or message they copy. Runs the built
// app in an isolated headless Chromium against a real `server` process (temporary data directory,
// real SQLite, real Git checkpoints) and the local Responses-protocol test gateway. Every draft is
// written by the real slide editor opened from a real reply; the app removes them on its own paths:
// startup, a Review rollback that truncates the chat, and deleting a chat from the sidebar.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { APPROVE_ONCE, makeWorkspace, plainTurn, toolTurn } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, clickElement, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";

const OUTLINE = 'textarea[aria-describedby="slide-outline-help"]';
const FROM_REPLY = "Turn this reply into slides";
const TOOLS = '[data-workspace-region="tools"]';
const DRAFT_KEYS = `Object.keys(localStorage).filter((key) => key.startsWith("noexp-slides:")).sort()`;
const draftKey = (conversationId, messageId) => `noexp-slides:${conversationId}/${messageId}/${messageId}-deck`;
const DELEGATE = JSON.stringify({ status: "completed", conclusion: "Checked the release notes", evidence: [{ refId: "ref-1", label: "notes" }], role: "reviewer" });

test("[CREAO-05] the running app removes a slide draft at startup, on a truncating checkpoint rollback and on chat deletion, and builds a reply deck from the visible text", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-slide-drafts-"));
  const gateway = await createGateway();
  let server, client, browser;
  let bodyError;
  try {
    const distDir = await ensureTestDistDir(path.join(dir, "dist"));
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port });
    client = await connect(server, gateway.baseUrl);
    const g = { client, gateway };

    // A chat bound to a real Git folder with two real turns, each leaving a turn checkpoint.
    const deck = await client.command("create_conversation", { title: "Deck chat", activeModel: BENCH_MODEL });
    await client.command("bind_workspace", { conversationId: deck.id, workspaceRoot: makeWorkspace(dir, "repo", { "notes.txt": "notes\n" }) });
    const one = await plainTurn(g, deck.id, "creao05-one", "first", "# Kept deck\nTurn one");
    const two = await toolTurn(
      g,
      deck.id,
      "creao05-two",
      [{ name: "write", args: { path: "turn2.txt", content: "turn 2\n" } }],
      {
        content: "[[creao05-two]] second",
        onApproval: APPROVE_ONCE,
        script: (_r, seq) =>
          seq === 0
            ? {
                chunks: [],
                toolCalls: [
                  {
                    id: "call_creao05-two_0",
                    name: "write",
                    arguments: JSON.stringify({ path: "turn2.txt", content: "turn 2\n" }),
                  },
                ],
              }
            : { chunks: ["# Dropped deck\nTurn two"] },
      },
    );
    assert.equal(one.timedOut || two.timedOut, false, "both real turns finish");
    const checkpoints = (await client.command("get_workspace_status", { conversationId: deck.id })).checkpoints ?? [];
    assert.ok(checkpoints.some((cp) => cp.label === "Turn 2"), "the second turn leaves its own checkpoint");
    // A second chat whose reply mixes a delegate result (shown as a card) with ordinary text.
    const other = await client.command("create_conversation", { title: "Other chat", activeModel: BENCH_MODEL });
    const mixed = await plainTurn(g, other.id, "creao05-mixed", "report",
      `<untrusted_tool_output tool="delegate">${DELEGATE}</untrusted_tool_output>\n\n# Release plan\nShip on Friday`);
    assert.equal(mixed.timedOut, false);

    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
    await page.call("Runtime.enable");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    await page.call("Page.navigate", { url: server.baseUrl });
    const js = (expression) => page.evaluate(expression);
    const keys = () => js(DRAFT_KEYS);
    const article = (id) => `article[data-message-id="${id}"]`;
    const select = async (title) => {
      await selectHistoryItem(page, title);
      await until(() => js(`document.querySelector("main")?.textContent.includes(${JSON.stringify(title)})`), "The chat should load: " + title);
    };
    // Opens the deck of one reply through its own action and edits it, which the editor keeps on this device.
    const editReplyDeck = async (messageId, expectInitial, edited) => {
      await until(() => js(`(() => { const b = document.querySelector('${article(messageId)} button[aria-label="${FROM_REPLY}"]');
        if (!b) return false; b.focus(); return true; })()`), "The reply offers a deck: " + messageId);
      await clickButton(page, article(messageId), FROM_REPLY);
      await until(() => js(`document.querySelector(${JSON.stringify(OUTLINE)})?.value === ${JSON.stringify(expectInitial)}`),
        "The deck opens from the reply text: " + expectInitial);
      await until(() => js(`(() => { const box = document.querySelector(${JSON.stringify(OUTLINE)});
        if (!box || box.disabled) return false; box.focus(); box.select(); return document.activeElement === box; })()`), "The outline becomes editable");
      await page.call("Input.insertText", { text: edited });
      await until(async () => (await keys()).includes(draftKey(messageId === mixed.assistantMessageId ? other.id : deck.id, messageId)),
        "The edited deck is kept on this device");
    };
    // Clicks a sidebar row action with real mouse events; row actions show while the row has focus.
    const clickRowAction = async (title, label) => {
      const find = `[...document.querySelectorAll('aside span')].find((s) => !s.childElementCount && s.textContent.trim() === ${JSON.stringify(title)})
        ?.closest('.group')?.querySelector('button[aria-label=${JSON.stringify(label)}]')`;
      const point = await until(() => js(`(() => { const b = ${find}; if (!b) return null; b.focus();
        const r = b.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2;
        return b.contains(document.elementFromPoint(x, y)) ? { x, y } : null; })()`), `${label} should be reachable for ${title}`);
      await page.call("Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
      for (const type of ["mousePressed", "mouseReleased"]) await page.call("Input.dispatchMouseEvent", { type, button: "left", clickCount: 1, ...point });
    };

    await until(() => js("document.querySelector('aside')?.textContent.includes('Other chat')"), "History lists both chats");
    await select(deck.title);
    await editReplyDeck(one.assistantMessageId, "# Kept deck\nTurn one", "# Kept deck\nEdited turn one");
    await editReplyDeck(two.assistantMessageId, "# Dropped deck\nTurn two", "# Dropped deck\nEdited turn two");

    // The mixed reply shows its delegate card, and its deck holds only the text the reply shows.
    await select(other.title);
    await until(() => js(`!!document.querySelector('${article(mixed.assistantMessageId)} [data-testid=delegate-result-card]')`), "The delegate result shows as a card");
    await editReplyDeck(mixed.assistantMessageId, "# Release plan\nShip on Friday", "# Release plan\nShip on Monday");
    const live = [draftKey(deck.id, one.assistantMessageId), draftKey(deck.id, two.assistantMessageId), draftKey(other.id, mixed.assistantMessageId)].sort();
    assert.deepEqual(await keys(), live);

    // Startup: drafts of a chat that no longer exists and drafts not keyed by a chat are removed.
    await js(`localStorage.setItem("noexp-slides:deck-legacy", '{"source":"old"}');
      localStorage.setItem("noexp-slides:gone-chat/gone-msg/gone-msg-deck", '{"source":"gone"}')`);
    await page.call("Page.reload", {});
    await until(() => js("document.querySelector('aside')?.textContent.includes('Other chat')"), "The reloaded app lists both chats");
    await until(async () => JSON.stringify(await keys()) === JSON.stringify(live), "Startup removes the drafts of missing chats and unowned drafts");

    // A Review rollback to before turn 2 that also truncates the chat drops that turn's draft only.
    await select(deck.title);
    if (!(await js(`!!document.querySelector(${JSON.stringify(TOOLS)})?.checkVisibility()`))) await clickButton(page, "body", "Toggle right workspace");
    await clickButton(page, TOOLS, "Review");
    await until(() => js(`[...document.querySelectorAll('select[aria-label="Select checkpoint"] option')].some((o) => o.textContent.startsWith("Turn 2 "))`),
      "Review lists the turn checkpoints");
    await js(`(() => {
      const box = document.querySelector('select[aria-label="Select checkpoint"]');
      const value = [...box.options].find((o) => o.textContent.startsWith("Turn 2 ")).value;
      Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set.call(box, value);
      box.dispatchEvent(new Event("change", { bubbles: true }));
    })()`);
    await clickElement(page, '[data-testid="review-rollback-button"]');
    await until(() => js(`(() => { const box = [...document.querySelectorAll('[data-testid="review-pane"] label')]
      .find((l) => l.textContent.trim() === "Also truncate chat")?.querySelector('input'); if (!box) return false; if (!box.checked) box.click(); return box.checked; })()`),
      "The rollback offers to truncate the chat");
    await clickElement(page, '[data-testid="review-confirm-rollback"]');
    await until(() => js(`!document.querySelector('${article(two.assistantMessageId)}') && !!document.querySelector('${article(one.assistantMessageId)}')`),
      "The chat shows only turn 1 after the rollback");
    const tree = await client.command("get_conversation_tree", { conversationId: deck.id });
    assert.equal(two.assistantMessageId in tree.nodes, false, "the server dropped turn 2");
    assert.equal(one.assistantMessageId in tree.nodes, true);
    await until(async () => !(await keys()).includes(draftKey(deck.id, two.assistantMessageId)), "The dropped turn's draft is removed");
    assert.deepEqual(await keys(), [draftKey(deck.id, one.assistantMessageId), draftKey(other.id, mixed.assistantMessageId)].sort());

    // Deleting the chat from the sidebar removes its drafts once the undo window has passed.
    await clickRowAction(deck.title, "Delete conversation");
    await clickRowAction(deck.title, "Confirm delete conversation");
    await until(async () => !(await client.command("list_conversations", { query: null })).some((c) => c.id === deck.id),
      "The chat is deleted after the undo window", 20_000);
    await until(async () => JSON.stringify(await keys()) === JSON.stringify([draftKey(other.id, mixed.assistantMessageId)]),
      "Deleting the chat removes its drafts and keeps the other chat's");
    assert.deepEqual(errors, []);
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
});

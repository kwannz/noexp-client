// CREAO-01: the global search dialog in the real app, against the real server, real SQLite, real Git
// worktrees and a separate test Chromium. The model gateway is the local protocol test gateway.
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
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, clickElement, pressKey, startTestChromium, until } from "./helpers/chromium.mjs";

const DIALOG = 'div[role="dialog"]';
const CTRL_SHIFT = 2 | 8;

test("[CREAO-01] the sidebar search button and Ctrl+Shift+F open a dialog that finds chats by text, folder, worktree and branch, opens them, starts a new chat, reports empty results and failed searches", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-global-search-"));
  const gateway = await createGateway();
  let server, browser;
  let bodyError;
  try {
    const distDir = await ensureTestDistDir(path.join(dir, "dist"));
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port });
    const client = await connect(server, gateway.baseUrl);
    const create = (title) => client.command("create_conversation", { title, activeModel: BENCH_MODEL });
    const other = await create("Other repo chat");
    const launch = await create("Launch notes");
    const unbound = await create("Switchback waypoints");
    // `%` and `_` in a folder name are literal: "MAP_100%" must not also find "MAPx1000".
    const launchRepo = makeWorkspace(dir, "MAP_100%");
    await client.command("bind_workspace", { conversationId: launch.id, workspaceRoot: launchRepo });
    await client.command("bind_workspace", { conversationId: other.id, workspaceRoot: makeWorkspace(dir, "MAPx1000") });
    await client.command("create_git_worktree", { conversationId: launch.id, branchName: "topic/launch" });
    // A side chat that matches stays out of the results, as it stays out of the sidebar.
    const side = await client.command("fork_conversation", { conversationId: launch.id });
    await client.command("rename_conversation", { conversationId: side.id, title: "Launch side" });

    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => {
      errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text);
    });
    await page.call("Runtime.enable");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    await page.call("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await page.call("Page.navigate", { url: server.baseUrl });
    const js = (expression) => page.evaluate(expression);
    const key = (value, code, modifiers = 0) => pressKey(page, value, code, modifiers);
    const options = () => js(`[...document.querySelectorAll('${DIALOG} [role="option"]')].map((o) =>
      [o.closest('[role="group"]').getAttribute("aria-label"), o.querySelector(".text-sm").textContent, o.getAttribute("aria-selected") === "true"])`);
    const dialogText = () => js(`document.querySelector('${DIALOG}')?.textContent ?? null`);
    const search = async (text) => {
      await js(`(() => { const el = document.querySelector('${DIALOG} input'); el.focus(); el.select(); })()`);
      await page.call("Input.insertText", { text });
    };
    const settled = (expected, description) => until(async () => {
      const busy = await js(`document.querySelector('${DIALOG} [role="listbox"]')?.getAttribute("aria-busy")`);
      return busy === "false" && JSON.stringify(await options()) === JSON.stringify(expected);
    }, description);
    const mainShows = (title) => until(() => js(`(() => { const m = document.querySelector("main"); return Boolean(m && (m.textContent.includes(${JSON.stringify(title)}) || m.getAttribute("aria-label")?.includes(${JSON.stringify(title)}))); })()`),
      "The chat should open: " + title);

    await until(() => js(`document.querySelector('aside')?.textContent.includes("Switchback waypoints")`), "The sidebar lists the chats");

    await t.test("the sidebar button opens the dialog with New chat first and the main chats by last update", async () => {
      await clickButton(page, "aside", "Search chats");
      await until(() => js(`document.querySelector('${DIALOG} input') === document.activeElement`), "Focus enters the search input");
      await settled([
        ["New Chat", "New Chat", true],
        ["Chats", "Launch notes", false],
        ["Chats", "Other repo chat", false],
        ["Chats", "Switchback waypoints", false],
      ], "An empty query lists New chat and every main chat by last update, side chats excluded");
    });

    await t.test("a folder name matches literally, groups the workspace, and Enter opens its latest matching chat", async () => {
      await search("map_100%");
      await settled([
        ["New Chat", "New Chat", true],
        ["Workspaces", "MAP_100%", false],
        ["Chats", "Launch notes", false],
      ], "Only the MAP_100% workspace and its main chat match");
      assert.match(await dialogText(), /topic\/launch/, "the workspace row names its worktree branch");
      await key("ArrowDown", "ArrowDown");
      await settled([
        ["New Chat", "New Chat", false],
        ["Workspaces", "MAP_100%", true],
        ["Chats", "Launch notes", false],
      ], "ArrowDown selects the workspace row");
      await key("Enter", "Enter");
      await until(async () => (await dialogText()) === null, "Enter closes the dialog");
      await mainShows("Launch notes");
      await until(() => js(`document.querySelector('aside')?.textContent.includes("Other repo chat")`),
        "Closing the dialog clears its query, so the sidebar lists every chat again");
    });

    await t.test("Ctrl+Shift+F opens it, a branch and a title match, and a click opens a chat", async () => {
      await key("F", "KeyF", CTRL_SHIFT);
      await until(() => js(`document.querySelector('${DIALOG} input') === document.activeElement`), "The shortcut opens the dialog");
      await search("TOPIC/LAUNCH");
      await settled([
        ["New Chat", "New Chat", true],
        ["Workspaces", "MAP_100%", false],
        ["Chats", "Launch notes", false],
      ], "The worktree branch finds its workspace and chat");
      await search("switchback");
      await settled([["New Chat", "New Chat", true], ["Chats", "Switchback waypoints", false]], "A title matches");
      await clickElement(page, `${DIALOG} [role="group"][aria-label="Chats"] [role="option"]`);
      await until(async () => (await dialogText()) === null, "Clicking a result closes the dialog");
      await mainShows("Switchback waypoints");
      assert.equal(unbound.title, "Switchback waypoints");
    });

    await t.test("no match shows the empty state and Escape returns focus to the search button", async () => {
      await clickButton(page, "aside", "Search chats");
      await search("no such words anywhere");
      await settled([["New Chat", "New Chat", true]], "Only New chat remains");
      assert.match(await dialogText(), /No matching chats or workspaces/);
      await key("Escape", "Escape");
      await until(async () => (await dialogText()) === null, "Escape closes the dialog");
      await until(() => js(`document.activeElement?.getAttribute("aria-label") === "Search chats"`), "Focus returns to the search button");
    });

    await t.test("a failed search is reported with Retry, which searches again", async () => {
      let failNext = true;
      const off = page.on("Fetch.requestPaused", ({ requestId, request }) => {
        const body = request.postData ? JSON.parse(request.postData) : null;
        if (failNext && body?.cmd === "list_conversations" && body.args?.query === "launch") {
          failNext = false;
          void page.call("Fetch.failRequest", { requestId, errorReason: "ConnectionRefused" });
        } else {
          void page.call("Fetch.continueRequest", { requestId });
        }
      });
      await page.call("Fetch.enable", { patterns: [{ urlPattern: "*/api/command", requestStage: "Request" }] });
      try {
        await clickButton(page, "aside", "Search chats");
        await search("launch");
        await until(() => js(`!!document.querySelector('${DIALOG} [role="alert"]')`), "The failed search is reported in the dialog");
        assert.deepEqual(await options(), [["New Chat", "New Chat", true]], "No stale results are shown for a failed search");
        await clickButton(page, DIALOG, "Retry");
        await settled([
          ["New Chat", "New Chat", true],
          ["Workspaces", "MAP_100%", false],
          ["Chats", "Launch notes", false],
        ], "Retry searches again and shows the results");
        assert.equal(await js(`!!document.querySelector('${DIALOG} [role="alert"]')`), false);
        assert.equal(await js(`document.querySelector('${DIALOG} input') === document.activeElement`), true,
          "Retry hands the keyboard back to the search input");
      } finally {
        off();
        await page.call("Fetch.disable");
      }
    });

    await t.test("Enter on New chat starts a new chat", async () => {
      // The retried results are still open: the second row below New chat is the Launch notes chat.
      await key("ArrowDown", "ArrowDown");
      await key("ArrowDown", "ArrowDown");
      await key("Enter", "Enter");
      await mainShows("Launch notes");
      const before = (await client.command("list_conversations", { query: null })).length;
      await key("F", "KeyF", CTRL_SHIFT);
      await until(async () => {
        const rows = await options();
        const focused = await js(`document.querySelector('${DIALOG} input') === document.activeElement`);
        return focused && rows.length === 4 && rows[0][2] && rows[0][1] === "New Chat";
      }, "The dialog opens on an empty query with New chat selected and the input focused");
      await key("Enter", "Enter");
      await until(async () => (await dialogText()) === null, "Choosing New chat closes the dialog");
      await until(async () => (await client.command("list_conversations", { query: null })).length === before + 1,
        "A new conversation is created");
    });

    assert.deepEqual(errors, []);
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => server?.stop(),
      () => gateway.close(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});

// UX-01: the workbench tool panes against the real server, real SQLite, real Git and a real Chromium.
// Covers the unbound empty state, focus after close and cancel, the 390px layout and
// per-conversation tool input drafts.
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { build } from "vite";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, clickElement, pressKey, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";

const TOOLS = '[data-workspace-region="tools"]';
const SWITCHER = '[data-testid="narrow-pane-switcher"]';

test("[UX-01] tool panes: unbound empty state, focus after close and cancel, 390px layout and per-task drafts", async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  // Test mode never discovers the host ego lite; an explicit binary would make the Browser tab open it.
  if (process.env.EGO_BROWSER_BIN) return t.skip("EGO_BROWSER_BIN would let the Browser tab start a real ego lite");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-tool-panes-"));
  const gateway = await createGateway();
  let server, client, browser;
  try {
    const distDir = path.join(dir, "dist");
    await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
    const documents = path.join(dir, "documents");
    await mkdir(documents);
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port,
      extraEnv: { NOEXP_WORKSPACE_DOCUMENTS_DIR: documents } });
    client = await connect(server, gateway.baseUrl);
    const unbound = await client.command("create_conversation", { title: "Unbound task", activeModel: BENCH_MODEL });
    const bound = await client.command("create_conversation", { title: "Bound task", activeModel: BENCH_MODEL });
    const repo = makeWorkspace(dir, "repo", { "notes.txt": "fanout fixture\n" });
    await client.command("bind_workspace", { conversationId: bound.id, workspaceRoot: repo });

    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    await page.call("Page.navigate", { url: server.baseUrl + "/#token=" + encodeURIComponent(server.accessCode) });
    const click = (scope, label) => clickButton(page, scope, label);
    const key = (value, code, modifiers = 0) => pressKey(page, value, code, modifiers);
    const js = (expression) => page.evaluate(expression);
    const visible = (selector) => js(`!!document.querySelector(${JSON.stringify(selector)})?.checkVisibility()`);
    // True when keyboard focus is on the element with this test id or accessible name.
    const focusedOn = (name) => js(`(() => { const el = document.activeElement;
      return el?.dataset?.testid === ${JSON.stringify(name)} || el?.getAttribute("aria-label") === ${JSON.stringify(name)}; })()`);
    const select = async (title) => {
      await selectHistoryItem(page, title);
      await until(() => js(`document.querySelector("main")?.textContent.includes(${JSON.stringify(title)})`), "The selected task should load: " + title);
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
      await click("header", "Tools");
      await click("header", "Remote SSH Terminal");
      await until(() => js(`document.querySelector('div[role="dialog"]')?.contains(document.activeElement)`), "Keyboard focus enters the SSH drawer", 2000);
      await key("Escape", "Escape");
      await until(() => focusedOn("topnav-tools-trigger"), "Closing the SSH drawer returns focus to the Tools menu button", 2000);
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

    await page.call("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 1, mobile: false });
    await t.test("at 390px every tool pane fits the viewport and closing returns keyboard focus", async () => {
      for (const tab of ["Files", "Terminal", "Review", "ego lite"]) {
        await click(SWITCHER, "Tools");
        await click(TOOLS, await tabLabel(tab));
        await until(noHorizontalOverflow, `${tab} must fit 390px without horizontal overflow`, 3000);
      }
      await click(SWITCHER, "Tools");
      await click(TOOLS, "Close right workspace");
      await until(() => js(`(() => { const el = document.activeElement;
        return el !== document.body && el.checkVisibility() && (document.querySelector(${JSON.stringify(SWITCHER)}).contains(el) || el === document.querySelector("main textarea")); })()`),
      "Closing the tools at 390px leaves keyboard focus on a visible control", 2000);
      await click("header", "Tools");
      await click("header", "Remote SSH Terminal");
      const drawer = 'div[role="dialog"]';
      await until(() => js(`(() => { const d = document.querySelector(${JSON.stringify(drawer)}); if (!d?.checkVisibility()) return false;
        const r = d.getBoundingClientRect(); return r.left >= -0.5 && r.right <= innerWidth + 0.5 && document.documentElement.scrollWidth <= innerWidth; })()`),
      "The SSH drawer fits 390px");
      await until(() => js(`document.querySelector(${JSON.stringify(drawer)}).contains(document.activeElement)`), "Keyboard focus enters the SSH drawer", 2000);
      await key("Escape", "Escape");
      // The narrow layout hands focus to the visible main composer when an overlay closes.
      await until(async () => (await focusedOn("topnav-tools-trigger")) || js('document.activeElement === document.querySelector("main textarea")'),
        "Closing the SSH drawer returns focus to the Tools button or the visible composer", 2000);
    });
    await page.call("Emulation.clearDeviceMetricsOverride");
  } finally {
    await browser?.stop();
    client?.close();
    await server?.stop();
    await gateway.close();
    await rm(dir, { recursive: true, force: true });
  }
});

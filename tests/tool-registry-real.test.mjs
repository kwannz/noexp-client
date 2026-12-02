// UI-04-REG: every tool of the tool registry, in the real app (production build, real server,
// real SQLite and Git, real Chromium), opens from its single entry at 1440px and at 390px, gives
// keyboard focus back to that entry when it closes, and no capability of the former duplicate
// entries is lost.
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { build } from "vite";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, clickElement, pressKey, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

const TOOLS = '[data-workspace-region="tools"]';
const DIALOG = 'div[role="dialog"][aria-modal="true"]';
const MENU_TRIGGER = { "tools-menu": "topnav-tools-trigger", "system-menu": "topnav-system-trigger" };
// The entry element of each TopNav button tool.
const BUTTON_ENTRY = {
  budget: '[data-tool-entry="budget"]',
  tasks: '[data-testid="background-tasks-pill"]',
  settings: '[data-tool-entry="settings"]',
};
// Every capability the shell offered before UI-04-REG, with the place it is reached now.
const CAPABILITIES = {
  drawers: ["skills", "memory", "plugins", "tasks", "budget", "diagnostics", "rules", "roles", "settings"],
  hubTabs: { tasks: ["Tasks", "Workflows", "Schedules"], diagnostics: ["Trace", "Monitor", "Feedback"] },
  // Desktop is native-only; the web shell never offered it.
  toolArea: ["files", "diff", "preview", "browser", "terminal", "review"],
};

const cacheDir = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", ".test-cache");

test("[UI-04-REG] each registered tool opens from its single entry at 1440px and 390px, focus returns to it, and no capability is lost", async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  if (process.env.EGO_BROWSER_BIN) return t.skip("EGO_BROWSER_BIN would let the Browser tab start a real ego lite");
  await mkdir(cacheDir, { recursive: true });
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-tool-registry-"));
  const harnessDir = await mkdtemp(path.join(cacheDir, "tool-registry-real-"));
  const gateway = await createGateway();
  let server, client, browser;
  try {
    const registry = await bundleHarness(harnessDir, "registry", [
      'export { DRAWER_TOOLS, toolAreaTabs } from "@/app/toolRegistry";',
      'export { createTranslator } from "@/core/i18n";',
    ]);
    const en = registry.createTranslator("en");
    const drawers = registry.DRAWER_TOOLS.map(({ id, entry, labelKey }) => ({ id, entry, label: en(labelKey) }));
    const areaTabs = registry.toolAreaTabs(false).map(({ id, labelKey }) => ({ id, label: en(labelKey) }));
    assert.deepEqual(drawers.map((tool) => tool.id).sort(), [...CAPABILITIES.drawers].sort(), "every drawer capability is registered");
    assert.deepEqual(areaTabs.map((tool) => tool.id), CAPABILITIES.toolArea, "every web tool area capability is registered");

    const distDir = path.join(dir, "dist");
    await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
    server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port });
    client = await connect(server, gateway.baseUrl);
    const task = await client.command("create_conversation", { title: "Registry task", activeModel: BENCH_MODEL });
    await client.command("bind_workspace", { conversationId: task.id, workspaceRoot: makeWorkspace(dir, "repo", { "a.txt": "a\n" }) });

    browser = await startTestChromium(executable, path.join(dir, "chromium"));
    const page = await browser.open("about:blank");
    const errors = [];
    page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
    await page.call("Runtime.enable");
    await page.call("Page.enable");
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
    // `__withoutCheckVisibility(true)` removes Element.checkVisibility, as in Safari/WKWebView
    // before 17.4 (vite targets safari15 and the desktop app uses the system WebView), while the
    // app closes a tool and moves focus; the shared click helpers need it back afterwards.
    await page.call("Page.addScriptToEvaluateOnNewDocument", { source: `{
      const native = Element.prototype.checkVisibility;
      Object.defineProperty(window, "__shown", { value: (el) => native.call(el) });
      Object.defineProperty(window, "__withoutCheckVisibility", { value: (on) => {
        if (on) delete Element.prototype.checkVisibility; else Element.prototype.checkVisibility = native;
      } });
    }` });
    await page.call("Page.navigate", { url: server.baseUrl });
    const js = (expression) => page.evaluate(expression);
    const key = (value, code) => pressKey(page, value, code);
    const visible = (selector) => js(`(() => { const el = document.querySelector(${JSON.stringify(selector)}); return !!el && __shown(el); })()`);
    const focusedOn = (selector) => js(`document.activeElement === document.querySelector(${JSON.stringify(selector)})`);
    // The drawer on screen: a closed drawer stays mounted, slid out past the right edge.
    const dialogOpen = () => js(`[...document.querySelectorAll(${JSON.stringify(DIALOG)})]
      .find((d) => __shown(d) && d.getBoundingClientRect().left < innerWidth - 1)?.getAttribute("aria-label") ?? null`);
    const focusInDialog = () => js(`[...document.querySelectorAll(${JSON.stringify(DIALOG)})].some((d) => __shown(d) && d.contains(document.activeElement))`);
    const entryCount = (id) => js(`document.querySelectorAll('[data-tool-entry="${id}"]').length`);

    await until(() => js("document.querySelector('aside')?.textContent.includes('Registry task')"), "History should list the task");
    await selectHistoryItem(page, task.title);
    await until(() => js(`document.querySelector("main")?.textContent.includes(${JSON.stringify(task.title)})`), "The task should load");

    // Opens a drawer tool from its single entry and returns the selector of that entry.
    const openDrawerTool = async (tool) => {
      if (tool.entry in MENU_TRIGGER) {
        const trigger = `[data-testid="${MENU_TRIGGER[tool.entry]}"]`;
        await clickElement(page, trigger);
        await until(() => visible(`[role="menu"] [data-tool-entry="${tool.id}"]`), `${tool.id} is listed in its menu`);
        const items = await js(`[...document.querySelectorAll('[role="menu"] [data-tool-entry]')].map((el) => el.dataset.toolEntry)`);
        assert.deepEqual(items, drawers.filter((other) => other.entry === tool.entry).map((other) => other.id), "the menu lists exactly its registry tools");
        await clickElement(page, `[role="menu"] [data-tool-entry="${tool.id}"]`);
        return trigger;
      }
      await clickElement(page, BUTTON_ENTRY[tool.id]);
      return BUTTON_ENTRY[tool.id];
    };

    for (const [width, height] of [[1440, 900], [390, 844]]) {
      await page.call("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
      await until(() => js(`innerWidth === ${width}`), `The viewport is ${width}px`);

      await t.test(`${width}px: every drawer tool opens from its single entry and closing returns focus to it`, async () => {
        for (const tool of drawers) {
          if (tool.id in BUTTON_ENTRY) assert.equal(await js(`document.querySelectorAll(${JSON.stringify(BUTTON_ENTRY[tool.id])}).length`), 1, `${tool.id} has one entry`);
          else assert.equal(await entryCount(tool.id), 0, `${tool.id} has no entry outside its closed menu`);
          const trigger = await openDrawerTool(tool);
          const drawer = `${DIALOG}[aria-label=${JSON.stringify(await until(dialogOpen, `${tool.id} opens its drawer`))}]`;
          await until(focusInDialog, `Keyboard focus enters the ${tool.id} drawer`, 2000);
          const hubTabs = CAPABILITIES.hubTabs[tool.id] ?? [];
          for (const label of hubTabs) {
            await clickButton(page, drawer, label);
            await until(() => js(`[...document.querySelectorAll(${JSON.stringify(drawer + ' button[aria-pressed="true"]')})].some((b) => b.textContent.trim() === ${JSON.stringify(label)})`),
              `${tool.id} shows its ${label} tab`);
          }
          await js("__withoutCheckVisibility(true)");
          await key("Escape", "Escape");
          await until(async () => (await dialogOpen()) === null, `${tool.id} closes on Escape`);
          await until(() => focusedOn(trigger), `Closing ${tool.id} returns focus to its entry`, 2000);
          await js("__withoutCheckVisibility(false)");
          assert.deepEqual(errors, [], `closing ${tool.id} without Element.checkVisibility must not throw`);
        }
      });

      await t.test(`${width}px: every tool area tab opens from the right tool area and closing returns focus to its toggle`, async () => {
        const toggle = 'header button[aria-label="Toggle right workspace"]';
        await clickElement(page, toggle);
        await until(() => visible(TOOLS), "The right tool area opens");
        const tabs = await js(`[...document.querySelector(${JSON.stringify(TOOLS)}).querySelectorAll('.workspace-tool-tabs button')].map((b) => b.textContent.trim())`);
        // The browser tab adds its live session count to its name once a session is open.
        const named = (label, tool) => label === tool.label || (tool.id === "browser" && label.startsWith(tool.label + " ("));
        assert.equal(tabs.length, areaTabs.length, "one tab per registry tool area tool");
        areaTabs.forEach((tool, index) => assert.ok(named(tabs[index], tool), `tab ${index} is ${tool.id}: ${tabs[index]}`));
        for (const [index, tool] of areaTabs.entries()) {
          await clickButton(page, TOOLS, tabs[index]);
          await until(() => js(`[...document.querySelectorAll('${TOOLS} .workspace-tool-tabs button')][${index}]?.getAttribute("aria-pressed") === "true"`),
            `${tool.id} opens in the tool area`);
        }
        const close = await until(() => js(`(() => { const b = [...document.querySelectorAll('${TOOLS} button[aria-label="Close right workspace"]')].find((el) => __shown(el));
          if (!b) return null; const r = b.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`), "The tool area offers to close");
        await js("__withoutCheckVisibility(true)");
        for (const type of ["mousePressed", "mouseReleased"]) await page.call("Input.dispatchMouseEvent", { type, button: "left", clickCount: 1, ...close });
        await until(async () => !(await visible(TOOLS)), "The tool area closes");
        if (width >= 1024) await until(() => focusedOn(toggle), "Closing the tool area returns focus to its toggle", 2000);
        else await until(() => js(`document.activeElement !== document.body && __shown(document.activeElement)`), "Closing the tool area at 390px leaves focus on a visible control", 2000);
        await js("__withoutCheckVisibility(false)");
        assert.deepEqual(errors, [], "closing the tool area without Element.checkVisibility must not throw");
      });
    }

    await page.call("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await t.test("the former duplicate entries are gone and their capabilities stay reachable", async () => {
      // The left area lists projects only: no tool shortcuts.
      const sidebarButtons = await js(`[...document.querySelectorAll('aside button')].map((b) => b.textContent.trim())`);
      for (const label of ["Skills", "Memory", "Plugins", ...drawers.map((tool) => tool.label)]) assert.ok(!sidebarButtons.includes(label), `sidebar ${label}`);
      // Settings no longer launches Rules, Roles or Plugins; those open from their own menu entries.
      await clickElement(page, BUTTON_ENTRY.settings);
      await until(dialogOpen, "Settings opens");
      const settingsButtons = await js(`[...document.querySelector('${DIALOG}[aria-label="Settings"]').querySelectorAll('button')].map((b) => b.textContent.trim())`);
      for (const label of ["Safety Rules", "Agent Roles", "MCP Plugins"]) assert.ok(!settingsButtons.includes(label), `settings ${label}`);
      await key("Escape", "Escape");
      await until(async () => (await dialogOpen()) === null, "Settings closes");
      // The workspace bar's Diff action shows the changes in the right tool area, not a second drawer.
      if (!(await visible('[data-testid="workspace-diff-button"]'))) await clickElement(page, '[data-testid="environment-switcher"]');
      await clickElement(page, '[data-testid="workspace-diff-button"]');
      await until(() => visible('[data-testid="review-pane"]'), "Diff opens the Review tab of the right tool area");
      assert.equal(await dialogOpen(), null, "no diff drawer opens");
    });
    assert.deepEqual(errors, [], "the app must not throw");
  } finally {
    await browser?.stop();
    client?.close();
    await server?.stop();
    await gateway.close();
    await rm(dir, { recursive: true, force: true });
    await rm(harnessDir, { recursive: true, force: true });
  }
});

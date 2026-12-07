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
import { ensureTestDistDir } from "./helpers/dist.mjs";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { makeWorkspace } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, clickElement, pressKey, selectHistoryItem, startTestChromium, until } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

const TOOLS = '[data-workspace-region="tools"]';
const DIALOG = 'div[role="dialog"][aria-modal="true"]';
// CREAO-UI-01: the entry element of a tool: a sidebar row, the sidebar's bottom row, or a TopNav button.
const SIDEBAR_TOGGLE = '[data-testid="topnav-sidebar-toggle"]';
const sidebarEntry = (id) => `aside [data-tool-entry="${id}"]`;
const buttonEntry = (id) => `header [data-tool-entry="${id}"]`;
// Every capability the shell offered before UI-04-REG, with the place it is reached now.
const CAPABILITIES = {
  drawers: ["skills", "memory", "plugins", "roles", "tasks", "budget", "feedback", "settings"],
  hubTabs: { tasks: ["Tasks", "Workflows", "Schedules"] },
  // Desktop is native-only; the web shell never offered it.
  toolArea: ["files", "preview", "browser", "terminal", "review"],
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
  let bodyError;
  try {
    const registry = await bundleHarness(harnessDir, "registry", [
      'export { SURFACE_TOOLS, toolAreaTabs } from "@/app/toolRegistry";',
      'export { createTranslator } from "@/core/i18n";',
    ]);
    const en = registry.createTranslator("en");
    const drawers = registry.SURFACE_TOOLS.map(({ id, entry, labelKey, pagePath }) => ({ id, entry, pagePath, label: en(labelKey) }));
    const areaTabs = registry.toolAreaTabs(false).map(({ id, labelKey }) => ({ id, label: en(labelKey) }));
    assert.deepEqual(drawers.map((tool) => tool.id).sort(), [...CAPABILITIES.drawers].sort(), "every drawer capability is registered");
    assert.deepEqual(areaTabs.map((tool) => tool.id), CAPABILITIES.toolArea, "every web tool area capability is registered");

    const distDir = await ensureTestDistDir(path.join(dir, "dist"));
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
      .find((d) => !d.inert && d.getAttribute("aria-hidden") !== "true" && __shown(d) && d.getBoundingClientRect().left < innerWidth - 1)?.getAttribute("aria-label") ?? null`);
    const focusInDialog = () => js(`[...document.querySelectorAll(${JSON.stringify(DIALOG)})].some((d) => !d.inert && __shown(d) && d.contains(document.activeElement))`);
    const entryCount = (id) => js(`document.querySelectorAll('[data-tool-entry="${id}"]').length`);

    await until(() => js("document.querySelector('aside')?.textContent.includes('Registry task')"), "History should list the task");
    await selectHistoryItem(page, task.title);
    await until(() => js(`(() => { const m = document.querySelector("main"); return !!m && (m.getAttribute("aria-label") === ${JSON.stringify(task.title)} || m.textContent.includes(${JSON.stringify(task.title)})); })()`), "The task should load");

    // Opens a drawer tool from its single entry and returns the selector of the control focus
    // returns to: the entry itself, or the TopNav sidebar toggle when the narrow sidebar drawer
    // closed as the tool opened.
    const openDrawerTool = async (tool, narrow) => {
      if (tool.entry === "topnav-button") {
        await clickElement(page, buttonEntry(tool.id));
        return buttonEntry(tool.id);
      }
      if (narrow) {
        await clickElement(page, SIDEBAR_TOGGLE);
        await until(() => js(`(() => { const a = document.querySelector("aside"); const r = a?.getBoundingClientRect(); return !!r && r.left >= -0.5 && !a.closest("[inert]"); })()`), "The sidebar drawer opens");
      }
      assert.ok(tool.entry === "sidebar" || tool.entry === "sidebar-footer", `${tool.id} has a known entry`);
      await clickElement(page, sidebarEntry(tool.id));
      return narrow ? SIDEBAR_TOGGLE : sidebarEntry(tool.id);
    };

    for (const [width, height] of [[1440, 900], [390, 844]]) {
      await page.call("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
      await until(() => js(`innerWidth === ${width}`), `The viewport is ${width}px`);

      await t.test(`${width}px: every drawer tool opens from its single entry and closing returns focus to it`, async () => {
        for (const tool of drawers) {
          assert.equal(await entryCount(tool.id), 1, `${tool.id} has one entry`);
          const trigger = await openDrawerTool(tool, width < 768);
          let drawer;
          if (tool.pagePath) {
            drawer = '[data-testid="entity-view"]';
            await until(() => visible(drawer), `${tool.id} opens its full page`);
            assert.equal(await js("location.pathname"), tool.pagePath);
            assert.equal(await dialogOpen(), null, "full pages are not modal drawers");
            await until(() => js(`document.querySelector(${JSON.stringify(drawer)})?.contains(document.activeElement)`), `Keyboard focus enters the ${tool.id} page`, 2000);
          } else {
            drawer = `${DIALOG}[aria-label=${JSON.stringify(await until(dialogOpen, `${tool.id} opens its drawer`))}]`;
            await until(focusInDialog, `Keyboard focus enters the ${tool.id} drawer`, 2000);
          }
          const hubTabs = CAPABILITIES.hubTabs[tool.id] ?? [];
          for (const label of hubTabs) {
            await clickButton(page, drawer, label);
            await until(() => js(`[...document.querySelectorAll(${JSON.stringify(drawer + ' button[aria-pressed="true"]')})].some((b) => b.textContent.trim() === ${JSON.stringify(label)})`),
              `${tool.id} shows its ${label} tab`);
          }
          await js("__withoutCheckVisibility(true)");
          await key("Escape", "Escape");
          await until(async () => tool.pagePath ? !(await visible('[data-testid="entity-view"]')) : (await dialogOpen()) === null, `${tool.id} closes on Escape`);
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
        await until(() => focusedOn(toggle), `Closing the tool area at ${width}px returns focus to its toggle`, 2000);
        await js("__withoutCheckVisibility(false)");
        assert.deepEqual(errors, [], "closing the tool area without Element.checkVisibility must not throw");
      });
    }

    await page.call("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
    await t.test("1440px: the sidebar header flips the layout left to right and back, persisting both sides", async () => {
      await until(() => js("innerWidth === 1440"), "The viewport is 1440px");
      const expandedSidebar = () => js(`(() => {
        const a = document.querySelector('[data-testid="sidebar-flip-side"]')?.closest("aside");
        return !!a && __shown(a) && a.getBoundingClientRect().width > 100 && !a.closest("[inert]");
      })()`);
      await until(() => js(`!!document.querySelector('[data-testid="sidebar-flip-side"]')
        || !!document.querySelector('[data-testid="sidebar-rail"]')`), "The wide layout settles before flipping");
      if (!(await expandedSidebar())) {
        await clickElement(page, SIDEBAR_TOGGLE);
        await until(expandedSidebar, "The expanded sidebar opens for the flip control");
      }
      const sidebarSide = () => js(`(() => {
        const a = document.querySelector('[data-testid="sidebar-flip-side"]')?.closest("aside");
        if (!a || !__shown(a)) return null;
        return a.getBoundingClientRect().left < innerWidth / 2 ? "left" : "right";
      })()`);
      const storedSide = () => js(`JSON.parse(localStorage.getItem("noexp-layout-v1-wide") ?? "null")?.sidebar?.side ?? null`);
      assert.equal(await sidebarSide(), "left", "the sidebar starts on the left");
      await clickElement(page, '[data-testid="sidebar-flip-side"]');
      await until(async () => (await sidebarSide()) === "right", "the sidebar moves to the right");
      assert.equal(await storedSide(), "right", "the right side is persisted in the wide layout");
      await clickElement(page, '[data-testid="sidebar-flip-side"]');
      await until(async () => (await sidebarSide()) === "left", "the sidebar flips back to the left");
      assert.equal(await storedSide(), "left", "the left side is persisted in the wide layout");
    });

    await t.test("the former duplicate entries are gone and their capabilities stay reachable", async () => {
      assert.equal(await js(`document.querySelector('[data-testid="sidebar-more-trigger"]') === null`), true,
        "the retired More menu trigger is absent from the real DOM");
      // The sidebar shows each of its registry tools once, and no other tool (CREAO-UI-01).
      const sidebarButtons = await js(`[...document.querySelectorAll('aside button')].map((b) => b.textContent.trim())`);
      for (const tool of drawers) {
        const count = sidebarButtons.filter((label) => label === tool.label).length;
        assert.equal(count, tool.entry === "sidebar" ? 1 : 0, `sidebar ${tool.label}`);
      }
      // Settings owns all five categories; Rules lives in Settings and Developer hosts Trace/Monitor.
      await clickElement(page, sidebarEntry("settings"));
      await until(dialogOpen, "Settings opens");
      const settingsDialog = `${DIALOG}[aria-label="Settings"]`;
      for (const section of ["account", "general", "instructions", "rules", "developer"]) {
        await until(() => visible(`${settingsDialog} [data-testid="settings-nav-${section}"]`), `Settings exposes the ${section} category`);
      }
      const settingsButtons = await js(`[...document.querySelector('${settingsDialog}').querySelectorAll('button')].map((b) => b.textContent.trim())`);
      for (const label of ["Agent Roles", "MCP Plugins"]) assert.ok(!settingsButtons.includes(label), `settings ${label}`);
      await clickElement(page, `${settingsDialog} [data-testid="settings-nav-rules"]`);
      await until(() => js(`document.querySelector(${JSON.stringify(settingsDialog)})?.textContent.includes("Fixed Safeguards (Read-only)")`), "Rules content renders in Settings");
      await clickElement(page, `${settingsDialog} [data-testid="settings-nav-developer"]`);
      await until(() => visible(`${settingsDialog} [data-testid="developer-diagnostics-tabs"]`), "Developer diagnostics tabs render");
      const developerTabs = await js(`[...document.querySelectorAll('[data-testid="developer-diagnostics-tabs"] button')].map((b) => ({ label: b.textContent.trim(), pressed: b.getAttribute("aria-pressed") }))`);
      assert.deepEqual(developerTabs.map((tab) => tab.label), ["Trace", "Monitor"], "Developer exposes only Trace and Monitor");
      assert.deepEqual(developerTabs.map((tab) => tab.pressed), ["true", "false"], "Trace is selected by default");
      assert.ok(!developerTabs.some((tab) => tab.label === "Feedback"), "Developer has no Feedback tab");
      await clickButton(page, '[data-testid="developer-diagnostics-tabs"]', "Monitor");
      await until(() => js(`[...document.querySelectorAll('[data-testid="developer-diagnostics-tabs"] button')].some((b) => b.textContent.trim() === "Monitor" && b.getAttribute("aria-pressed") === "true")`), "Monitor tab is selectable");
      await clickButton(page, '[data-testid="developer-diagnostics-tabs"]', "Trace");
      await until(() => js(`[...document.querySelectorAll('[data-testid="developer-diagnostics-tabs"] button')].some((b) => b.textContent.trim() === "Trace" && b.getAttribute("aria-pressed") === "true")`), "Trace tab is selectable");
      await key("Escape", "Escape");
      await until(async () => (await dialogOpen()) === null, "Settings closes");
      // The workspace bar's Diff action shows the changes in the right tool area, not a second drawer.
      if (!(await visible('[data-testid="workspace-diff-button"]'))) await clickElement(page, '[data-testid="environment-switcher"]');
      await clickElement(page, '[data-testid="workspace-diff-button"]');
      await until(() => visible('[data-testid="review-pane"]'), "Diff opens the Review tab of the right tool area");
      assert.equal(await dialogOpen(), null, "no diff drawer opens");

      // UI-ERG-05: at 1180px (<1240px), opening the split pane from the workspace bar collapses the
      // sidebar automatically, and Ctrl/Cmd+Shift+K or Ctrl/Cmd+Shift+B do not misfire shortcuts.
      const closeBtn = await until(() => js(`(() => { const b = [...document.querySelectorAll('${TOOLS} button[aria-label="Close right workspace"]')].find((el) => __shown(el));
        if (!b) return null; const r = b.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`), "The tool area close button is visible");
      for (const type of ["mousePressed", "mouseReleased"]) await page.call("Input.dispatchMouseEvent", { type, button: "left", clickCount: 1, ...closeBtn });
      await until(async () => !(await visible(TOOLS)), "The tool area closes before 1180px check");
      await page.call("Emulation.setDeviceMetricsOverride", { width: 1180, height: 900, deviceScaleFactor: 1, mobile: false });
      await until(() => js("innerWidth === 1180"), "The viewport is 1180px");
      const sidebarOpen = () => js(`(() => { const a = document.querySelector("aside:has(nav)"); return !!a && __shown(a) && a.getBoundingClientRect().width > 100 && !a.closest("[inert]"); })()`);
      if (!(await sidebarOpen())) {
        await clickElement(page, SIDEBAR_TOGGLE);
        await until(sidebarOpen, "Sidebar opens at 1180px");
      }
      // Shift+Ctrl+K and Shift+Ctrl+B must not toggle model palette or collapse the sidebar.
      for (const [k, code, vk] of [["K", "KeyK", 75], ["B", "KeyB", 66]]) {
        for (const type of ["rawKeyDown", "keyUp"]) {
          await page.call("Input.dispatchKeyEvent", { type, key: k, code, windowsVirtualKeyCode: vk, modifiers: 2 | 8 });
        }
      }
      await page.evaluate("new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))");
      assert.equal(await dialogOpen(), null, "Ctrl+Shift+K must not open the model palette");
      assert.equal(await sidebarOpen(), true, "Ctrl+Shift+B must not collapse the sidebar");
      if (!(await visible('[data-testid="workspace-diff-button"]'))) await clickElement(page, '[data-testid="environment-switcher"]');
      await clickElement(page, '[data-testid="workspace-diff-button"]');
      await until(() => visible('[data-testid="review-pane"]'), "Diff opens Review at 1180px");
      await until(async () => !(await sidebarOpen()), "Opening split pane from workspace bar at 1180px auto-collapses the sidebar");
    });
    assert.deepEqual(errors, [], "the app must not throw");
  } catch (error) {
    bodyError = error;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => client?.close(),
      () => server?.stop(),
      () => gateway.close(),
      () => rm(dir, { recursive: true, force: true }),
      () => rm(harnessDir, { recursive: true, force: true }),
    ], bodyError);
  }
});

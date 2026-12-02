// UI-04-REG: the TopNav menus, its tool buttons and the right tool area tabs are generated from
// the one tool registry, rendered through the real components with the real layout store.
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm } from "node:fs/promises";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";

const cacheDir = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", ".test-cache");
await mkdir(cacheDir, { recursive: true });
const outDir = await mkdtemp(path.join(cacheDir, "tool-registry-topnav-"));
test.after(() => rm(outDir, { recursive: true, force: true }));
const ui = await bundleHarness(outDir, "registry-topnav", [
  'export { TopNav } from "@/app/TopNav";',
  'export { ToolMenuItems, menuTools } from "@/app/ToolMenuItems";',
  'export { DRAWER_TOOLS, TOPNAV_BUTTON_TOOLS, toolAreaTabs } from "@/app/toolRegistry";',
  'export { useShellStore } from "@/app/shellStore";',
  'export { useChatStore } from "@/features/chat/store";',
  'export { useWorkflowStore } from "@/features/workflows/store";',
  'export { SplitWorkspace } from "@/app/SplitWorkspace";',
  'export { useLayoutStore } from "@/core/layoutStore";',
  'export { I18nProvider, createTranslator } from "@/core/i18n";',
], { liveZustand: true });
const h = React.createElement;
const en = ui.createTranslator("en");
const noop = () => {};
const render = (component, props) => renderToStaticMarkup(h(ui.I18nProvider, null, h(component, props)));
// The TopNav takes no per-tool props: no open flags and no onToggleX callbacks.
const navProps = {
  sidebarOpen: false, onToggleSidebar: noop, activeModelId: null, activeModel: null, onToggleModelPalette: noop,
  hasMessages: false, splitOpen: false, hasReadyArtifact: false, onToggleSplit: noop, config: null,
  resolvedTheme: "dark", onToggleQuickTheme: noop, pendingApprovalCount: 0, gatewayConnected: false,
};
const entriesIn = (html) => [...html.matchAll(/data-tool-entry="([a-z]+)"/g)].map((match) => match[1]);
const itemFor = (html, id) => html.match(new RegExp(`<button[^>]*data-tool-entry="${id}"[^>]*>[\\s\\S]*?</button>`))?.[0];

test("[UI-04-REG] the TopNav Tools and System menus list exactly the registry's menu tools, with their registry labels", (ctx) => {
  ctx.after(() => ui.useLayoutStore.getState().closeAllOverlays());
  const listed = {};
  for (const menu of ["tools", "system"]) {
    const html = render(ui.ToolMenuItems, { menu, onPick: noop });
    const expected = ui.DRAWER_TOOLS.filter((tool) => tool.entry === `${menu}-menu`);
    assert.ok(expected.length > 0, menu);
    assert.deepEqual(entriesIn(html), expected.map((tool) => tool.id), `${menu} menu items come from the registry`);
    for (const tool of expected) {
      assert.match(itemFor(html, tool.id), /role="menuitem"/);
      assert.ok(itemFor(html, tool.id).includes(`>${en(tool.labelKey)}<`), `${tool.id} shows its registry label`);
    }
    listed[menu] = expected.map((tool) => tool.id);
  }

  // The open drawer is read from the layout store: its item is checked and its menu trigger lit.
  const nav = () => render(ui.TopNav, navProps);
  const toolsTrigger = () => nav().match(/<button[^>]*data-testid="topnav-tools-trigger"[^>]*>/)[0];
  assert.doesNotMatch(toolsTrigger(), /border-strong/);
  ui.useLayoutStore.getState().openDrawer(listed.tools[0]);
  assert.match(itemFor(render(ui.ToolMenuItems, { menu: "tools", onPick: noop }), listed.tools[0]), /lucide-check/);
  assert.match(toolsTrigger(), /border-strong/, "the Tools trigger shows that one of its tools is open");
  ui.useLayoutStore.getState().openDrawer(listed.system[0]);
  assert.doesNotMatch(itemFor(render(ui.ToolMenuItems, { menu: "tools", onPick: noop }), listed.tools[0]), /lucide-check/);
  assert.doesNotMatch(toolsTrigger(), /border-strong/);
});

test("[UI-04-REG] every registered tool has exactly one entry: a TopNav menu item, a TopNav button, or a tool area tab", () => {
  const nav = render(ui.TopNav, navProps);
  const buttonTools = ui.DRAWER_TOOLS.filter((tool) => tool.entry === "topnav-button").map((tool) => tool.id);
  // Closed menus render no items, so the bar's entries are exactly the registry's button tools, in registry order.
  assert.deepEqual(entriesIn(nav), buttonTools, "the TopNav buttons are the registry's topnav-button tools");
  const menuIds = ["tools", "system"].flatMap((menu) => ui.menuTools(menu).map((tool) => tool.id));
  const drawerIds = ui.DRAWER_TOOLS.map((tool) => tool.id);
  assert.deepEqual([...menuIds, ...buttonTools].sort(), [...drawerIds].sort(), "each drawer tool sits in exactly one entry");
  assert.equal(new Set(drawerIds).size, drawerIds.length);

  const split = render(ui.SplitWorkspace, {
    open: true, isOverlay: false, isDragging: false, resolvedTheme: "dark", tab: "files", onTabChange: noop, onClose: noop,
    onOpenFolder: noop, spaces: [], spacesError: null, onRetrySpaces: async () => {}, activeSpaceId: null, onSelectSpace: noop,
    onAllocateSpace: async () => null, onReleaseSpace: async () => {}, onRunBrowserActions: async () => ({}),
    lastExecResult: null, artifact: null, onOpenLocalPreview: noop, pendingApprovals: [], onResolveApproval: async () => true,
  });
  const tabs = [...split.match(/class="[^"]*workspace-tool-tabs[^"]*"[\s\S]*?<\/div>/)[0].matchAll(/<button\b[^>]*>([\s\S]*?)<\/button>/g)]
    .map((match) => match[1].replace(/<[^>]+>/g, "").trim());
  const areaTools = ui.toolAreaTabs(false);
  assert.deepEqual(tabs, areaTools.map((tool) => en(tool.labelKey)), "the tool area tabs come from the registry, once each");
  assert.ok(!areaTools.some((tool) => tool.id === "desktop"), "the web shell has no Desktop tab");
  assert.ok(ui.toolAreaTabs(true).some((tool) => tool.id === "desktop"), "the desktop app adds its Desktop tab");
  for (const tool of areaTools) assert.ok(!drawerIds.includes(tool.id), `${tool.id} is not also a drawer`);
});

test("[UI-04-REG] TopNav draws each topnav-button tool with the registry entry's own button, live signals included", (ctx) => {
  const shell = ui.useShellStore.getState().mainSelection;
  const trees = ui.useChatStore.getState().trees;
  const jobs = ui.useWorkflowStore.getState().backgroundJobs;
  ctx.after(() => {
    ui.useShellStore.setState({ mainSelection: shell });
    ui.useChatStore.setState({ trees });
    ui.useWorkflowStore.setState({ backgroundJobs: jobs });
    ui.useLayoutStore.getState().closeAllOverlays();
  });
  // A task with context and one running background job: the budget figure and the task count are live.
  ui.useShellStore.setState({ mainSelection: { id: "task-1", phase: "ready" } });
  ui.useChatStore.setState({ trees: { "task-1": {
    conversation: { id: "task-1", rollingSummary: null }, activePath: ["m1"],
    budget: { totalContextTokens: 2000, contextWindow: 200000, utilizationPct: 1, systemProtocolTokens: 0 },
  } } });
  ui.useWorkflowStore.setState({ backgroundJobs: [{
    taskId: "bg-1", kind: "workflow", title: "Build", status: "running", logSummary: "",
    startedAt: "2026-12-02T00:00:00Z", updatedAt: "2026-12-02T00:00:00Z", cancellable: true,
  }] });
  ui.useLayoutStore.getState().openDrawer("tasks");
  const nav = render(ui.TopNav, navProps);
  assert.deepEqual(ui.TOPNAV_BUTTON_TOOLS.map((tool) => tool.id), ["budget", "tasks", "settings"]);
  for (const tool of ui.TOPNAV_BUTTON_TOOLS) {
    const own = render(tool.button, { tool, active: tool.id === "tasks", onClick: noop });
    assert.ok(nav.includes(own), `${tool.id} is drawn by its registry button`);
  }
  assert.match(itemFor(nav, "budget"), new RegExp(`aria-label="${en("nav.toggleBudgetAria")} 1%"`), "the budget figure comes from the active task");
  assert.match(itemFor(nav, "tasks"), /aria-pressed="true"/, "the open drawer lights its button");
  assert.match(itemFor(nav, "tasks"), />1<\/span>/, "the task button shows the running count");
  assert.match(itemFor(nav, "settings"), new RegExp(`aria-label="${en("nav.toggleSettingsAria")}"`));
});

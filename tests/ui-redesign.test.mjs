import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdir, mkdtemp, readFile, rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";

const cacheDir = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", ".test-cache");
await mkdir(cacheDir, { recursive: true });
const outDir = await mkdtemp(path.join(cacheDir, "ui-redesign-"));
test.after(() => rm(outDir, { recursive: true, force: true }));
const ui = await bundleHarness(outDir, "redesign", [
  'export { useTheme } from "@/core/theme";',
  'export { createTranslator, I18nProvider } from "@/core/i18n";',
  'export { en } from "@/core/i18n/en";',
  'export { zhCN } from "@/core/i18n/zh-CN";',
  'export { zhTW } from "@/core/i18n/zh-TW";',
  'export { useLayoutStore } from "@/core/layoutStore";',
  'export { deriveTopNavGroupIndicators, buildTopNavSystemMenuEntries } from "@/app/topNavLogic";',
  'export { BrandMark } from "@/ui/BrandMark";',
  'export { Sidebar } from "@/features/sidebar/Sidebar";',
  'export { MarkdownMessage } from "@/features/chat/MarkdownMessage";',
  'export { PluginsDrawer } from "@/features/plugins/PluginsDrawer";',
]);
const h = React.createElement;

function storageFor(entries = {}) {
  const values = new Map(Object.entries(entries));
  return {
    getItem(key) { return values.get(key) ?? null; },
    setItem(key, value) { values.set(key, String(value)); },
  };
}

function useLocalSettings(ctx, entries) {
  const storage = storageFor(entries);
  for (const [name, value] of Object.entries({ window: { localStorage: storage }, localStorage: storage })) {
    const previous = Object.getOwnPropertyDescriptor(globalThis, name);
    Object.defineProperty(globalThis, name, { configurable: true, writable: true, value });
    ctx.after(() => {
      if (previous) Object.defineProperty(globalThis, name, previous);
      else delete globalThis[name];
    });
  }
  return storage;
}

function render(component, props, initialLocale = "en") {
  return renderToStaticMarkup(h(ui.I18nProvider, { initialLocale }, h(component, props)));
}

test("[UI-Redesign-1] theme and palette setters persist independent choices and recover invalid preferences", (ctx) => {
  const storage = useLocalSettings(ctx, { "prism-theme": "dark", "noexp-theme-preset": "invalid" });
  let current;
  function ThemeView() {
    current = ui.useTheme();
    return h("output", null, [current.theme, current.resolvedTheme, current.preset].join(" / "));
  }
  assert.match(renderToStaticMarkup(h(ThemeView)), />dark \/ dark \/ warm</);
  assert.equal(storage.getItem("noexp-theme"), "dark");
  current.setPreset("orchid");
  current.setTheme("light");
  assert.match(renderToStaticMarkup(h(ThemeView)), />light \/ light \/ orchid</);
  current.setPreset("codex");
  assert.match(renderToStaticMarkup(h(ThemeView)), />light \/ light \/ codex</);
  assert.equal(storage.getItem("prism-theme"), "light");
});

test("[UI-Redesign-2] the actual pre-paint script selects a theme before React and matches the Tauri script-src hash", async () => {
  const [html, conf] = await Promise.all([
    readFile(path.resolve("index.html"), "utf8"),
    readFile(path.resolve("crates/desktop/tauri.conf.json"), "utf8"),
  ]);
  const match = /<script>([\s\S]*?)<\/script>/.exec(html);
  assert.ok(match);
  for (const { stored, systemDark, expected, preset } of [
    { stored: { "noexp-theme": "light", "prism-theme": "dark", "noexp-theme-preset": "codex" }, systemDark: true, expected: "light", preset: "codex" },
    { stored: { "prism-theme": "dark", "noexp-theme-preset": "orchid" }, systemDark: false, expected: "dark", preset: "orchid" },
    { stored: { "noexp-theme": "system", "noexp-theme-preset": "invalid" }, systemDark: false, expected: "light", preset: "warm" },
  ]) {
    const classes = new Set();
    const root = {
      classList: { toggle(name, on) { if (on) classes.add(name); else classes.delete(name); } },
      style: {},
      dataset: {},
    };
    vm.runInNewContext(match[1], {
      document: { documentElement: root },
      localStorage: storageFor(stored),
      window: { matchMedia: () => ({ matches: systemDark }) },
    });
    assert.deepEqual(root.dataset, { theme: expected, themePreset: preset });
    assert.equal(root.style.colorScheme, expected);
    assert.deepEqual([...classes], [expected]);
  }
  const digest = createHash("sha256").update(match[1]).digest("base64");
  const policy = JSON.parse(conf).app.security.csp.split(";").map((directive) => directive.trim());
  const scriptSources = policy.find((directive) => directive.startsWith("script-src ")).split(/\s+/);
  assert.ok(scriptSources.includes("'sha256-" + digest + "'"), "Tauri must authorize the shipped inline script");
});

test("[UI-Redesign-3] the sidebar renders the same n_ artwork and wordmark as the application brand", () => {
  const mark = renderToStaticMarkup(h(ui.BrandMark, { size: 17, showWordmark: true }));
  assert.match(mark, /<svg[^>]+viewBox="0 0 24 24"/);
  assert.match(mark, /<path[^>]+d="M4\.5 18V8\.5/);
  assert.match(mark, /<path[^>]+d="M14\.5 18h5\.5"/);
  assert.match(mark, />noexp<\/span>/);
  const sidebar = render(ui.Sidebar, {
    open: true, isOverlay: true, searchQuery: "", conversations: [], activeConversationId: null,
    presets: [], activePresetId: null,
  });
  assert.ok(sidebar.includes(mark));
  assert.doesNotMatch(sidebar, />\s*[PN]\s*<\/span>/);
});

test("[UI-Sidebar-1] the sidebar leaves conversation space free of skill preset cards", () => {
  const sidebar = render(ui.Sidebar, {
    open: true, isOverlay: false, searchQuery: "", conversations: [], activeConversationId: null,
    presets: [{ id: "custom-sidebar-skill", title: "Sidebar preset regression", subtitle: "Card detail", icon: "code" }],
    activePresetId: null, onOpenSkillsDrawer() {},
  });
  assert.doesNotMatch(sidebar, /Sidebar preset regression|Card detail/);
  assert.ok(sidebar.includes(ui.createTranslator("en")("sidebar.quickSkills")));
});

test("[UI-Redesign-4] live menu indicators, shared drawer selection and commands use the three locale dictionaries", () => {
  const tools = ["skillsOpen", "schedulesOpen", "tasksOpen", "memoryOpen", "pluginsOpen", "workflowsOpen", "sshOpen"];
  const system = ["budgetOpen", "diagnosticsOpen", "monitorOpen", "feedbackOpen", "rulesOpen", "rolesOpen"];
  const idle = Object.fromEntries([...tools, ...system].map((key) => [key, false]));
  Object.assign(idle, { sshActive: false, sshError: false, runningBackgroundTasks: 0 });
  for (const key of [...tools, ...system]) {
    const state = ui.deriveTopNavGroupIndicators({ ...idle, [key]: true });
    assert.equal(state.toolsActive, tools.includes(key), key);
    assert.equal(state.systemActive, system.includes(key), key);
  }
  for (const [signals, tone] of [
    [{}, null], [{ sshActive: true }, "emerald"], [{ runningBackgroundTasks: 2 }, "cool"],
    [{ sshError: true, runningBackgroundTasks: 2 }, "rose"],
  ]) assert.equal(ui.deriveTopNavGroupIndicators({ ...idle, ...signals }).toolsAttentionTone, tone);

  const layout = ui.useLayoutStore.getState();
  const entries = ui.buildTopNavSystemMenuEntries({
    ...idle, budgetCompactLabel: "14%", onToggleBudgetDrawer: () => layout.openDrawer("budget"),
    onToggleDiagnostics: () => layout.openDiagnosticsTab("trace"),
    onToggleMonitor: () => layout.openDiagnosticsTab("monitor"),
    onToggleFeedback: () => layout.openDiagnosticsTab("feedback"),
    onOpenRules: () => layout.openDrawer("rules"), onOpenRoles: () => layout.openDrawer("roles"),
  });
  assert.deepEqual(entries.map((entry) => entry.id), ["budget", "diagnostics", "monitor", "feedback", "rules", "roles"]);
  for (const entry of entries) {
    entry.onSelect();
    const current = ui.useLayoutStore.getState();
    if (["diagnostics", "monitor", "feedback"].includes(entry.id)) {
      assert.equal(current.activeDrawer, "diagnostics");
      assert.equal(current.diagnosticsTab, entry.id === "diagnostics" ? "trace" : entry.id);
    } else assert.equal(current.activeDrawer, entry.id);
  }
  layout.closeAllOverlays();
  for (const [locale, dictionary] of [["en", ui.en], ["zh-CN", ui.zhCN], ["zh-TW", ui.zhTW]]) {
    const t = ui.createTranslator(locale);
    for (const key of [
      "settings.themePreset", "settings.themePresetDesc", "settings.preset.warm", "settings.preset.warmDesc",
      "settings.preset.codex", "settings.preset.codexDesc", "settings.preset.orchid", "settings.preset.orchidDesc",
      "nav.toolsMenu", "nav.systemMenu", "nav.diffTab", "nav.languageLabel", "nav.rulesItem", "nav.rolesItem",
      "sidebar.quickSkills", "sidebar.quickMemory", "sidebar.quickPlugins", "sidebar.quickSsh",
    ]) {
      assert.ok(Object.hasOwn(dictionary, key), locale + " " + key);
      assert.equal(t(key), dictionary[key]);
      assert.notEqual(t(key), key);
    }
  }
});

test("[UI-Redesign-5] the Plugins dialog renders responsive widths and both Markdown code presentations expose localized copy labels", () => {
  const plugins = render(ui.PluginsDrawer, { open: true, onClose() {} });
  const dialog = plugins.match(/<div\b[^>]*role="dialog"[^>]*>/)?.[0];
  assert.ok(dialog);
  assert.match(dialog, /\bw-full\b/);
  assert.match(dialog, /\bsm:w-\[540px\]/);
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = ui.createTranslator(locale);
    const fence = String.fromCharCode(96).repeat(3);
    const content = [fence + "bash", "pwd", fence, "", fence + "html", "<p>Example</p>", fence].join("\n");
    const markdown = render(ui.MarkdownMessage, { messageId: "markdown-test", content, onPreviewArtifact() {} }, locale);
    const copyButtons = [...markdown.matchAll(/<button\b[^>]*>([\s\S]*?)<\/button>/g)]
      .map((match) => match[1].replace(/<[^>]+>/g, "").trim())
      .filter((text) => text === t("common.copy"));
    assert.equal(copyButtons.length, 2, locale);
    assert.notEqual(t("common.copied"), t("common.copy"), locale);
  }
});

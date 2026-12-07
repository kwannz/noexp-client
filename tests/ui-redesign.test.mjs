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
  'export { SURFACE_TOOLS, toggleTool } from "@/app/toolRegistry";',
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
  const storage = useLocalSettings(ctx, { "noexp-theme": "dark", "noexp-theme-preset": "invalid" });
  let current;
  function ThemeView() {
    current = ui.useTheme();
    return h("output", null, [current.theme, current.resolvedTheme, current.preset].join(" / "));
  }
  assert.match(renderToStaticMarkup(h(ThemeView)), />dark \/ dark \/ paper</, "an unknown preset falls back to the Paper & Ink default (CREAO-UI-01)");
  current.setPreset("orchid");
  current.setTheme("light");
  assert.match(renderToStaticMarkup(h(ThemeView)), />light \/ light \/ orchid</);
  current.setPreset("codex");
  assert.match(renderToStaticMarkup(h(ThemeView)), />light \/ light \/ codex</);
  assert.equal(storage.getItem("noexp-theme"), "light");
  assert.equal(storage.getItem("noexp-theme-preset"), "codex");
});

test("[UI-Redesign-2] the actual pre-paint script selects a theme before React and matches the Tauri script-src hash", async () => {
  const [html, conf] = await Promise.all([
    readFile(path.resolve("index.html"), "utf8"),
    readFile(path.resolve("crates/desktop/tauri.conf.json"), "utf8"),
  ]);
  const match = /<script>([\s\S]*?)<\/script>/.exec(html);
  assert.ok(match);
  for (const { stored, systemDark, expected, preset } of [
    { stored: { "noexp-theme": "light", "noexp-theme-preset": "codex" }, systemDark: true, expected: "light", preset: "codex" },
    { stored: { "noexp-theme": "dark", "noexp-theme-preset": "orchid" }, systemDark: false, expected: "dark", preset: "orchid" },
    { stored: { "noexp-theme": "system", "noexp-theme-preset": "invalid" }, systemDark: false, expected: "light", preset: "paper" },
    { stored: { "noexp-theme": "dark", "noexp-theme-preset": "warm" }, systemDark: false, expected: "dark", preset: "warm" },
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

test("[UI-Sidebar-1] the sidebar leaves conversation space free of skill preset cards and of tool entries", () => {
  const sidebar = render(ui.Sidebar, {
    open: true, isOverlay: false, searchQuery: "", conversations: [], activeConversationId: null,
    presets: [{ id: "custom-sidebar-skill", title: "Sidebar preset regression", subtitle: "Card detail", icon: "code" }],
    activePresetId: null,
  });
  assert.doesNotMatch(sidebar, /Sidebar preset regression|Card detail/);
  // UI-04 / ADR-010, CREAO-UI-01: the sidebar component itself renders no tool entries; the app
  // passes in the rows it generates from the tool registry (src/app/SidebarNav.tsx).
  const buttons = [...sidebar.matchAll(/<button\b[^>]*>([\s\S]*?)<\/button>/g)].map((match) => match[1].replace(/<[^>]+>/g, "").trim());
  for (const label of ["Skills", "Memory", "Plugins"]) assert.ok(!buttons.includes(label), label);
});

test("[UI-Redesign-4] every drawer tool opens from the registry and its words exist in the three locale dictionaries", () => {
  const layout = ui.useLayoutStore.getState();
  for (const tool of ui.SURFACE_TOOLS.filter((candidate) => candidate.id !== "settings")) {
    layout.setDiagnosticsTab("monitor");
    ui.toggleTool(tool.id);
    const current = ui.useLayoutStore.getState();
    assert.equal(tool.opens === "page" ? current.activePage : current.activeDrawer, tool.id, tool.id);
    ui.toggleTool(tool.id);
    assert.equal(tool.opens === "page" ? ui.useLayoutStore.getState().activePage : ui.useLayoutStore.getState().activeDrawer, null, tool.id + " closes from the same entry");
  }
  layout.closeAllOverlays();
  for (const [locale, dictionary] of [["en", ui.en], ["zh-CN", ui.zhCN], ["zh-TW", ui.zhTW]]) {
    const t = ui.createTranslator(locale);
    for (const key of [
      "settings.themePreset", "settings.themePresetDesc", "settings.preset.paper", "settings.preset.paperDesc", "settings.preset.warm", "settings.preset.warmDesc",
      "settings.preset.codex", "settings.preset.codexDesc", "settings.preset.orchid", "settings.preset.orchidDesc",
      "nav.toolsMenu", "nav.languageLabel", "nav.feedbackTooltip",
      "settings.section.account", "settings.section.general", "settings.section.instructions",
      "settings.section.rules", "settings.section.developer",
      ...ui.SURFACE_TOOLS.map((tool) => tool.labelKey),
    ]) {
      assert.ok(Object.hasOwn(dictionary, key), locale + " " + key);
      assert.equal(t(key), dictionary[key]);
      assert.notEqual(t(key), key);
    }
  }
});

test("[UI-Redesign-5] the Integrations page fills its region and both Markdown code presentations expose localized copy labels", () => {
  const plugins = render(ui.PluginsDrawer, { open: true, onClose() {} });
  const page = plugins.match(/<section\b[^>]*data-testid="entity-view"[^>]*>/)?.[0];
  assert.ok(page);
  assert.match(page, /\bh-full\b/);
  assert.doesNotMatch(plugins, /aria-modal="true"/);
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

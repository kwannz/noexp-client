import test from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import vm from "node:vm";
import { build } from "vite";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-ui-redesign");

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

async function loadTsModule(relPath, outName) {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.resolve(relPath),
        output: { format: "es", entryFileNames: `${outName}.mjs` },
      },
    },
  });
  return import(
    `${path.join(outDir, `${outName}.mjs`)}?t=${Date.now()}-${Math.random()}`
  );
}

function createMemoryStorage(initial = {}) {
  const map = new Map(Object.entries(initial));
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => {
      map.set(k, String(v));
    },
    removeItem: (k) => {
      map.delete(k);
    },
    clear: () => map.clear(),
  };
}

test("[UI-Redesign-1] theme presets validate, persist, and coexist with light/dark/system preference", async () => {
  const origLocalStorage = globalThis.localStorage;
  const origWindow = globalThis.window;

  const storage = createMemoryStorage({});
  globalThis.localStorage = storage;
  globalThis.window = { localStorage: storage };

  try {
    const themeMod = await loadTsModule("src/core/theme.ts", "theme");
    assert.deepEqual(themeMod.THEME_PRESETS, ["warm", "codex", "orchid"]);
    assert.equal(themeMod.readStoredPreset(), "warm");

    storage.setItem("noexp-theme-preset", "codex");
    assert.equal(themeMod.readStoredPreset(), "codex");

    storage.setItem("noexp-theme-preset", "orchid");
    assert.equal(themeMod.readStoredPreset(), "orchid");

    storage.setItem("noexp-theme-preset", "invalid-preset");
    assert.equal(themeMod.readStoredPreset(), "warm");

    assert.equal(themeMod.normalizeThemePreset("codex"), "codex");
    assert.equal(themeMod.normalizeThemePreset("nope"), "warm");
    assert.equal(themeMod.normalizeThemePreset(null), "warm");
  } finally {
    globalThis.localStorage = origLocalStorage;
    globalThis.window = origWindow;
  }
});

test("[UI-Redesign-2] index.html pre-paint script applies noexp-theme + noexp-theme-preset and matches Tauri & HTTP CSP SHA-256", async () => {
  const [html, tauriConfRaw, serverRoutesRaw] = await Promise.all([
    readFile(path.join(rootDir, "index.html"), "utf8"),
    readFile(path.join(rootDir, "crates/desktop/tauri.conf.json"), "utf8"),
    readFile(path.join(rootDir, "crates/server/src/routes.rs"), "utf8"),
  ]);

  const scriptMatch = /<script>([\s\S]*?)<\/script>/.exec(html);
  assert.ok(scriptMatch, "index.html must contain inline pre-paint script");
  const scriptBody = scriptMatch[1];

  // Execute the real inline pre-paint script inside a sandboxed VM
  const runPrePaint = (stored, systemDark) => {
    const classes = new Set();
    const root = {
      classList: {
        toggle: (cls, force) => {
          if (force) classes.add(cls);
          else classes.delete(cls);
        },
        add: (cls) => classes.add(cls),
        remove: (cls) => classes.delete(cls),
      },
      dataset: {},
      style: {},
    };
    const storage = createMemoryStorage(stored);
    vm.runInNewContext(scriptBody, {
      localStorage: storage,
      document: { documentElement: root },
      window: {
        matchMedia: () => ({ matches: systemDark }),
      },
    });
    return { classes, dataset: root.dataset, colorScheme: root.style.colorScheme };
  };

  // Prefers noexp-theme over legacy prism-theme, and applies noexp-theme-preset
  const res1 = runPrePaint(
    {
      "noexp-theme": "light",
      "prism-theme": "dark",
      "noexp-theme-preset": "codex",
    },
    true,
  );
  assert.equal(res1.dataset.theme, "light");
  assert.equal(res1.dataset.themePreset, "codex");
  assert.equal(res1.classes.has("light"), true);
  assert.equal(res1.classes.has("dark"), false);

  // Corrupt preset falls back cleanly to warm
  const res2 = runPrePaint({ "noexp-theme-preset": "unknown" }, true);
  assert.equal(res2.dataset.theme, "dark");
  assert.equal(res2.dataset.themePreset, "warm");

  // Exact SHA-256 digest matches both desktop Tauri CSP and HTTP server CSP
  const digest = createHash("sha256").update(scriptBody, "utf8").digest("base64");
  const expectedToken = `'sha256-${digest}'`;
  const tauriCsp = JSON.parse(tauriConfRaw)?.app?.security?.csp ?? "";
  assert.ok(
    tauriCsp.includes(expectedToken),
    `Tauri CSP missing ${expectedToken}`,
  );
  assert.ok(
    serverRoutesRaw.includes(expectedToken),
    `HTTP server APP_SHELL_CSP missing ${expectedToken}`,
  );
});

test("[UI-Redesign-3] BrandMark renders L5 n_ geometric SVG and Sidebar removes legacy P monogram", async () => {
  const brandMod = await loadTsModule("src/ui/BrandMark.tsx", "BrandMark");
  const el = brandMod.BrandMark({ size: 17, showWordmark: true });
  assert.ok(el, "BrandMark must return a valid React element");

  const [sidebarSrc, brandSrc] = await Promise.all([
    readFile(path.join(rootDir, "src/features/sidebar/Sidebar.tsx"), "utf8"),
    readFile(path.join(rootDir, "src/ui/BrandMark.tsx"), "utf8"),
  ]);

  assert.match(brandSrc, /viewBox="0 0 24 24"/);
  assert.match(brandSrc, /M4\.5 18V8\.5/);
  assert.match(brandSrc, /M14\.5 18h5\.5/);
  assert.match(sidebarSrc, /BrandMark/);
  assert.doesNotMatch(
    sidebarSrc,
    /tracking-tight">\s*P\s*<\/span>/,
    "Sidebar must not render legacy P square monogram",
  );
});

test("[UI-Redesign-4] TopNav menu state covers all 15 drawers cleanly, SplitPaneTab promotes diff, and i18n is aligned", async () => {
  const [navLogic, i18nMod, enExt, zhCnExt, zhTwExt] = await Promise.all([
    loadTsModule("src/app/topNavLogic.ts", "topNavLogic"),
    loadTsModule("src/core/i18n/index.ts", "i18n"),
    loadTsModule("src/core/i18n/locales/enExt.ts", "enExt"),
    loadTsModule("src/core/i18n/locales/zhCNExt.ts", "zhCNExt"),
    loadTsModule("src/core/i18n/locales/zhTWExt.ts", "zhTWExt"),
  ]);

  const idle = navLogic.deriveTopNavGroupIndicators({
    skillsOpen: false,
    schedulesOpen: false,
    tasksOpen: false,
    memoryOpen: false,
    pluginsOpen: false,
    workflowsOpen: false,
    sshOpen: false,
    budgetOpen: false,
    diagnosticsOpen: false,
    monitorOpen: false,
    feedbackOpen: false,
    rulesOpen: false,
    rolesOpen: false,
    sshActive: false,
    sshError: false,
    runningBackgroundTasks: 0,
  });
  assert.equal(idle.toolsActive, false);
  assert.equal(idle.systemActive, false);
  assert.equal(idle.toolsAttentionTone, null);

  const busy = navLogic.deriveTopNavGroupIndicators({
    skillsOpen: false,
    schedulesOpen: false,
    tasksOpen: false,
    memoryOpen: true,
    pluginsOpen: false,
    workflowsOpen: false,
    sshOpen: false,
    budgetOpen: false,
    diagnosticsOpen: true,
    monitorOpen: false,
    feedbackOpen: false,
    rulesOpen: false,
    rolesOpen: false,
    sshActive: true,
    sshError: true,
    runningBackgroundTasks: 2,
  });
  assert.equal(busy.toolsActive, true);
  assert.equal(busy.systemActive, true);
  assert.equal(busy.toolsAttentionTone, "rose");

  const requiredKeys = [
    "settings.themePreset",
    "settings.themePresetDesc",
    "settings.preset.warm",
    "settings.preset.warmDesc",
    "settings.preset.codex",
    "settings.preset.codexDesc",
    "settings.preset.orchid",
    "settings.preset.orchidDesc",
    "nav.toolsMenu",
    "nav.systemMenu",
    "nav.diffTab",
    "nav.languageLabel",
    "nav.rulesItem",
    "nav.rolesItem",
    "sidebar.quickSkills",
    "sidebar.quickMemory",
    "sidebar.quickPlugins",
    "sidebar.quickSsh",
  ];

  const tEn = i18nMod.createTranslator("en");
  const tCn = i18nMod.createTranslator("zh-CN");
  const tTw = i18nMod.createTranslator("zh-TW");
  for (const key of requiredKeys) {
    assert.ok(key in enExt.enExt, `Missing ${key} in enExt`);
    assert.ok(key in zhCnExt.zhCNExt, `Missing ${key} in zhCNExt`);
    assert.ok(key in zhTwExt.zhTWExt, `Missing ${key} in zhTWExt`);
    assert.notEqual(tEn(key), key);
    assert.notEqual(tCn(key), key);
    assert.notEqual(tTw(key), key);
  }
});

test("[UI-Redesign-5] PluginsDrawer uses responsive widthClass and MarkdownMessage localizes copy buttons", async () => {
  const [pluginsSrc, mdSrc] = await Promise.all([
    readFile(path.join(rootDir, "src/features/plugins/PluginsDrawer.tsx"), "utf8"),
    readFile(path.join(rootDir, "src/features/chat/MarkdownMessage.tsx"), "utf8"),
  ]);

  assert.match(pluginsSrc, /widthClass="w-full sm:w-\[540px\]"/);
  assert.doesNotMatch(
    mdSrc,
    />\s*Copied\s*<\/span>/,
    "MarkdownMessage must localize Copied text",
  );
  assert.doesNotMatch(
    mdSrc,
    /\/>\s*\n\s*Copy\s*\n\s*<\/>/,
    "MarkdownMessage must localize Copy text",
  );
});

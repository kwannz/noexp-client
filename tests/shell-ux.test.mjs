import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-stage3-shell-ux");

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

async function importTsModule(relPath, outName) {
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
  return import(`${path.join(outDir, `${outName}.mjs`)}?t=${Date.now()}`);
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
    _map: map,
  };
}

test("[A-12][U-14] product rename to noexp, legacy prism-* localStorage migration, and clean trilingual dictionaries", async () => {
  const [indexHtml, enSrc, zhCnSrc, zhTwSrc] = await Promise.all([
    readFile(path.join(rootDir, "index.html"), "utf8"),
    readFile(path.join(rootDir, "src/core/i18n/en.ts"), "utf8"),
    readFile(path.join(rootDir, "src/core/i18n/zh-CN.ts"), "utf8"),
    readFile(path.join(rootDir, "src/core/i18n/zh-TW.ts"), "utf8"),
  ]);

  assert.match(indexHtml, /<title>noexp<\/title>/);
  assert.doesNotMatch(indexHtml, /<title>.*Prism.*<\/title>/i);

  for (const [label, src] of [
    ["en.ts", enSrc],
    ["zh-CN.ts", zhCnSrc],
    ["zh-TW.ts", zhTwSrc],
  ]) {
    assert.doesNotMatch(
      src,
      /\bPrism\b/,
      `${label} must not contain deprecated product name 'Prism'`,
    );
  }

  // Runtime check: legacy prism-* keys migrate cleanly to noexp-* keys
  const origLocalStorage = globalThis.localStorage;
  const origWindow = globalThis.window;
  const storage = createMemoryStorage({
    "prism-theme": "light",
    "prism-locale": "zh-CN",
    "prism-model-prefs-v1": JSON.stringify({
      pinnedIds: ["gpt-5.4"],
      customModels: [],
    }),
  });
  globalThis.localStorage = storage;
  globalThis.window = { localStorage: storage };

  try {
    const [themeMod, i18nMod, modelsMod] = await Promise.all([
      importTsModule("src/core/theme.ts", "theme"),
      importTsModule("src/core/i18n/index.ts", "i18n"),
      importTsModule("src/core/models.ts", "models"),
    ]);

    assert.equal(themeMod.readStoredPreference(), "light");
    assert.equal(storage.getItem("noexp-theme"), "light");

    assert.equal(i18nMod.detectInitialLocale(), "zh-CN");
    assert.equal(storage.getItem("noexp-locale"), "zh-CN");

    const prefs = modelsMod.loadModelPreferences();
    assert.deepEqual(prefs.pinnedIds, ["gpt-5.4"]);
    assert.ok(storage.getItem("noexp-model-prefs-v1"));
  } finally {
    globalThis.localStorage = origLocalStorage;
    globalThis.window = origWindow;
  }
});

test("[U-11][U-09] 7.1 three-part error translator localizes structured errors & separates user approval decline", async () => {
  const [errorsMod, i18nMod] = await Promise.all([
    importTsModule("src/core/errors/index.ts", "errors"),
    importTsModule("src/core/i18n/index.ts", "i18n-err"),
  ]);

  const tZh = i18nMod.createTranslator("zh-CN");

  const netErr = {
    code: "NET-001",
    class: "transient",
    message: "raw upstream socket reset 10.0.0.1:443",
    detail: "gateway connect error: tcp reset 10.0.0.1:443",
    causes: ["connection reset by peer"],
    runId: "run-42",
  };
  const describedNet = errorsMod.describeAppError(netErr, tZh);
  assert.equal(describedNet.code, "NET-001");
  assert.equal(describedNet.runId, "run-42");
  assert.ok(describedNet.summary.length > 0);
  assert.ok(describedNet.nextStep.length > 0);
  assert.doesNotMatch(
    describedNet.summary,
    /10\.0\.0\.1|socket reset/,
    "user-facing summary must not dump raw backend English/network detail",
  );
  assert.match(describedNet.diagnosticText, /NET-001/);
  assert.match(describedNet.diagnosticText, /run-42/);
  assert.equal(errorsMod.isUserApprovalDecline(netErr), false);

  const bugErr = {
    code: "BUG-001",
    class: "bug",
    message: "invariant violated",
    detail: "assertion failed in state machine",
    causes: [],
    runId: "run-99",
  };
  const describedBug = errorsMod.describeAppError(bugErr, tZh);
  assert.equal(describedBug.code, "BUG-001");
  assert.equal(describedBug.class, "bug");
  assert.equal(describedBug.summary, tZh("error.bug.summary"));
  assert.equal(describedBug.nextStep, tZh("error.bug.next"));

  const grdErr = {
    code: "GRD-001",
    class: "user_fixable",
    message: "Approval rejected by user",
    detail: "Approval rejected by user",
    causes: [],
    runId: null,
  };
  assert.equal(errorsMod.isUserApprovalDecline(grdErr), true);
  assert.equal(
    errorsMod.isUserApprovalDecline("ApprovalRejected: user declined"),
    true,
  );
  const describedGrd = errorsMod.describeAppError(grdErr, tZh);
  assert.equal(describedGrd.code, "GRD-001");
  assert.equal(describedGrd.summary, tZh("error.grd.summary"));
  assert.equal(describedGrd.nextStep, tZh("error.grd.next"));
});

test("[D-04][U-06][S-04][T-09][U-13] SettingsDrawer unsaved guard, single-click sync, S-04 keychain & unit explanation", async () => {
  const [settingsMod, settingsSrc] = await Promise.all([
    importTsModule("src/features/settings/SettingsDrawer.tsx", "SettingsDrawer"),
    readFile(
      path.join(rootDir, "src/features/settings/SettingsDrawer.tsx"),
      "utf8",
    ),
  ]);

  const baseConfig = {
    gatewayBaseUrl: "https://api.example.com/v1",
    apiKey: "",
    hasApiKey: true,
    apiKeyHint: "sk-...9999",
    keychainDegraded: false,
    defaultModel: "gpt-5.4",
    globalUserRules: "",
    maxSelfHealRetries: 3,
  };

  assert.equal(
    settingsMod.isSettingsDraftDirty({ ...baseConfig }, baseConfig),
    false,
  );
  assert.equal(
    settingsMod.isSettingsDraftDirty(
      { ...baseConfig, gatewayBaseUrl: "https://changed.example.com/v1" },
      baseConfig,
    ),
    true,
  );
  assert.equal(
    settingsMod.isSettingsDraftDirty(
      { ...baseConfig, apiKey: "sk-new-secret" },
      baseConfig,
    ),
    true,
  );
  assert.equal(
    settingsMod.isSettingsDraftDirty(
      { ...baseConfig, globalUserRules: "Be concise." },
      baseConfig,
    ),
    true,
  );
  assert.equal(
    settingsMod.isSettingsDraftDirty(
      { ...baseConfig, hasApiKey: false, apiKeyHint: null },
      baseConfig,
    ),
    true,
  );

  // D-04: unsaved confirmation on close
  assert.match(settingsSrc, /settings\.unsavedTitle/);
  assert.match(settingsSrc, /onClose=\{requestClose\}/);

  // U-06: single-click sync saves first and proceeds directly to onSyncModels
  assert.match(
    settingsSrc,
    /handleSyncClick[\s\S]*?onSaveConfig\([\s\S]*?await onSyncModels\(\)/,
  );

  // S-04 & T-09 & U-13: keychain status + unit explanation + estimated badge
  assert.match(settingsSrc, /keychainDegraded/);
  assert.match(settingsSrc, /settings\.priceUnitNote/);
  assert.match(settingsSrc, /isEstimated/);
});

test("[D-07][U-09][U-10] useHarnessEvents preserves search query on done, handles neutral decline & responsive preview", async () => {
  const [eventsMod, eventsSrc] = await Promise.all([
    importTsModule("src/app/useHarnessEvents.ts", "useHarnessEvents"),
    readFile(path.join(rootDir, "src/app/useHarnessEvents.ts"), "utf8"),
  ]);

  assert.equal(eventsMod.shouldAutoOpenPreviewSplit(768), false);
  assert.equal(eventsMod.shouldAutoOpenPreviewSplit(1023), false);
  assert.equal(eventsMod.shouldAutoOpenPreviewSplit(1024), true);
  assert.equal(eventsMod.shouldAutoOpenPreviewSplit(1440), true);

  // D-07: harness:done re-queries listConversations with active searchQueryRef.current
  assert.match(
    eventsSrc,
    /searchQueryRef\.current\.trim\(\)[\s\S]*?ipc[\s\S]*?listConversations\(activeQuery \? activeQuery : null\)/,
  );

  // U-09: approval decline is surfaced neutrally as info toast rather than error
  assert.match(eventsSrc, /isUserApprovalDecline\(errText\)/);
  assert.match(eventsSrc, /showToast\(approvalDeclinedText,\s*"info"\)/);
});

test("[U-03][U-04][U-08][U-13] TopNav hides empty context pill, drops gateway pulse, adapts shortcuts & adds Diagnostics entry", async () => {
  const topNavSrc = await readFile(
    path.join(rootDir, "src/app/TopNav.tsx"),
    "utf8",
  );

  assert.match(topNavSrc, /\{hasMessages\s*&&\s*\(/);
  assert.doesNotMatch(
    topNavSrc,
    /!gatewayConnected[\s\S]{0,300}animate-pulse/,
    "disconnected gateway button must not pulse",
  );
  assert.match(topNavSrc, /formatShortcut\("⌘K", "Ctrl\+K"\)/);
  assert.match(topNavSrc, /nav\.multiplierTooltip/);
  assert.match(topNavSrc, /nav\.estimatedModel/);
  assert.match(topNavSrc, /onToggleDiagnostics/);
});

test("[U-12] Dialog and Drawer implement focus trap, focus restoration, Escape handling & ARIA dialog roles", async () => {
  const primitivesSrc = await readFile(
    path.join(rootDir, "src/ui/primitives.tsx"),
    "utf8",
  );

  assert.match(primitivesSrc, /function useFocusTrap\(/);
  assert.match(primitivesSrc, /role="dialog"/);
  assert.match(primitivesSrc, /aria-modal="true"/);
  assert.match(primitivesSrc, /prevFocused\.focus\(/);
  assert.match(primitivesSrc, /e\.key !== "Tab"/);
  assert.match(primitivesSrc, /e\.key === "Escape"/);
});

test("[Diagnostics][7.4] buildRunTraceTree nests child runs under parent runs and ErrorToast wires Diagnostics", async () => {
  const [diagMod, toastSrc, appSrc] = await Promise.all([
    importTsModule(
      "src/features/diagnostics/DiagnosticsDrawer.tsx",
      "DiagnosticsDrawer",
    ),
    readFile(path.join(rootDir, "src/app/ErrorToast.tsx"), "utf8"),
    readFile(path.join(rootDir, "src/App.tsx"), "utf8"),
  ]);

  const groups = diagMod.buildRunTraceTree([
    {
      runId: "run-parent",
      parentRunId: null,
      conversationId: "conv-1",
      seq: 1,
      ts: "2026-12-01T00:00:01Z",
      phase: "compiling_prompt",
      turn: 1,
      attempt: 1,
      step: 0,
      role: "assistant",
      event: "run_started",
      errorCode: null,
      summary: "Run started",
    },
    {
      runId: "run-child",
      parentRunId: "run-parent",
      conversationId: "conv-1",
      seq: 1,
      ts: "2026-12-01T00:00:02Z",
      phase: "executing_tool",
      turn: 1,
      attempt: 1,
      step: 1,
      role: "tool",
      event: "tool_called",
      errorCode: null,
      summary: "browser navigate",
    },
    {
      runId: "run-parent",
      parentRunId: null,
      conversationId: "conv-1",
      seq: 2,
      ts: "2026-12-01T00:00:03Z",
      phase: "completed",
      turn: 1,
      attempt: 1,
      step: 2,
      role: "assistant",
      event: "run_finished",
      errorCode: null,
      summary: "Completed",
    },
  ]);

  assert.equal(groups.length, 1);
  assert.equal(groups[0].runId, "run-parent");
  assert.equal(groups[0].events.length, 2);
  assert.equal(groups[0].children.length, 1);
  assert.equal(groups[0].children[0].runId, "run-child");
  assert.equal(groups[0].children[0].events[0].event, "tool_called");
  assert.equal(groups[0].children[0].events[0].phase, "executing_tool");

  assert.match(toastSrc, /diag\.whatHappened/);
  assert.match(toastSrc, /diag\.copyDiagnostics/);
  assert.match(appSrc, /DiagnosticsDrawer/);
  assert.match(appSrc, /openDiagnosticsForRun/);
});

test("[U-19][R-11] all feature panels use useI18n and contain zero empty catch blocks", async () => {
  const localizedPanels = [
    "src/features/settings/SettingsDrawer.tsx",
    "src/features/diagnostics/DiagnosticsDrawer.tsx",
    "src/features/ask/HitlApprovalBanner.tsx",
    "src/features/context/TokenBudgetDrawer.tsx",
    "src/features/browser/BrowserPane.tsx",
    "src/features/preview/LiveStudioPane.tsx",
    "src/features/ssh/SshDrawer.tsx",
    "src/features/chat/ChatStream.tsx",
    "src/features/chat/Composer.tsx",
    "src/features/chat/RetryModelPopover.tsx",
    "src/features/chat/ReasoningAndTrace.tsx",
    "src/features/chat/MarkdownMessage.tsx",
    "src/features/models/ModelCommandPalette.tsx",
    "src/features/sidebar/Sidebar.tsx",
    "src/app/SplitWorkspace.tsx",
    "src/app/ErrorToast.tsx",
  ];

  for (const rel of localizedPanels) {
    const src = await readFile(path.join(rootDir, rel), "utf8");
    assert.match(src, /useI18n\(/, `${rel} must use useI18n()`);
    assert.doesNotMatch(
      src,
      /catch\s*(?:\([^)]*\))?\s*\{\s*\}/,
      `${rel} must not contain empty catch blocks`,
    );
  }

  // U-04: ChatStream welcome screen must not show pulsing disconnected gateway CTA
  const chatStreamSrc = await readFile(
    path.join(rootDir, "src/features/chat/ChatStream.tsx"),
    "utf8",
  );
  assert.doesNotMatch(chatStreamSrc, /animate-pulse/);
});

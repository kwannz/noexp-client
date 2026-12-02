import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleAndImport, bundleHarness } from "./helpers/ssr.mjs";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-ui-truthfulness");

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[T-01] default config does not fabricate $15 balance and UI removes fake balance/low-balance warning", async () => {
  assert.equal(
    fs.existsSync(path.join(rootDir, "src/lib/tauri.ts")),
    false,
    "browser-mode tauri.ts with local fallback config must not exist",
  );

  const [{ en }, { zhCN }, { zhTW }, uiHarness] = await Promise.all([
    bundleAndImport(outDir, "src/core/i18n/en.ts", "i18n-en-t01.mjs"),
    bundleAndImport(outDir, "src/core/i18n/zh-CN.ts", "i18n-zhcn-t01.mjs"),
    bundleAndImport(outDir, "src/core/i18n/zh-TW.ts", "i18n-zhtw-t01.mjs"),
    bundleHarness(
      outDir,
      "t01-ui-harness",
      [
        `export { SettingsDrawer } from "@/features/settings/SettingsDrawer";`,
        `export { TopNav } from "@/app/TopNav";`,
        `export { I18nProvider } from "@/core/i18n";`,
      ],
      { liveZustand: true },
    ),
  ]);

  for (const [locale, dict] of [
    ["en", en],
    ["zh-CN", zhCN],
    ["zh-TW", zhTW],
  ]) {
    assert.equal(
      "nav.lowBalance" in dict,
      false,
      `${locale} must not keep fabricated nav.lowBalance key`,
    );
    assert.equal(
      "settings.gatewayBalance" in dict,
      false,
      `${locale} must not keep fabricated settings.gatewayBalance key`,
    );
  }

  const baseConfig = {
    gatewayBaseUrl: "https://api.example.com/v1",
    apiKey: "",
    hasApiKey: true,
    apiKeyHint: "sk-...9999",
    keychainDegraded: false,
    defaultModel: "gpt-5.4",
    globalUserRules: "",
    maxSelfHealRetries: 3,
    defaultPermissionMode: "collaborate",
    strictGrounding: false,
    commandAllowPrefixes: [],
    commandDenyPrefixes: [],
  };

  const settingsHtml = renderToStaticMarkup(
    React.createElement(
      uiHarness.I18nProvider,
      null,
      React.createElement(uiHarness.SettingsDrawer, {
        open: true,
        onClose: () => {},
        config: baseConfig,
        models: [],
        theme: "system",
        onThemeChange: () => {},
        onSaveConfig: async () => true,
        onSyncModels: async () => {},
        onTestConnection: async () => ({
          ok: true,
          statusCode: 200,
          latencyMs: 10,
          modelCount: 0,
          errorCode: null,
          message: "ok",
        }),
        isSyncingModels: false,
      }),
    ),
  );
  assert.doesNotMatch(settingsHtml, /Gateway Balance|\$15\.00/);

  const topNavHtml = renderToStaticMarkup(
    React.createElement(
      uiHarness.I18nProvider,
      null,
      React.createElement(uiHarness.TopNav, {
        sidebarOpen: true,
        onToggleSidebar: () => {},
        activeModel: null,
        modelPaletteOpen: false,
        onToggleModelPalette: () => {},
        budget: null,
        hasMessages: false,
        budgetOpen: false,
        onToggleBudgetDrawer: () => {},
        activeSshProfile: null,
        sshOpen: false,
        onToggleSshDrawer: () => {},
        splitOpen: false,
        splitTab: "browser",
        hasReadyArtifact: false,
        onToggleSplit: () => {},
        config: baseConfig,
        settingsOpen: false,
        onToggleSettings: () => {},
        resolvedTheme: "light",
        onToggleQuickTheme: () => {},
        pendingApprovalCount: 0,
        gatewayConnected: true,
      }),
    ),
  );
  assert.doesNotMatch(topNavHtml, /\$15\.00|Low balance/i);
});

test("[T-02] frontend transport does not seed any fake SSH host profiles", async () => {
  const transportMod = await bundleAndImport(
    outDir,
    "src/core/transport/index.ts",
    "transport-t02.mjs",
  );
  assert.equal("sshProfiles" in transportMod, false);
  assert.equal("sshProfiles" in transportMod.ipc, false);
});

test("[T-03] new SSH host form does not pre-fill fake host, username, label, or identity file", async () => {
  const mod = await bundleAndImport(
    outDir,
    "src/features/ssh/SshDrawer.tsx",
    "SshDrawer.mjs",
  );
  assert.equal(
    typeof mod.createEmptySshProfileDraft,
    "function",
    "SshDrawer must export createEmptySshProfileDraft",
  );
  const draft = mod.createEmptySshProfileDraft("2026-01-01T00:00:00.000Z");
  assert.equal(draft.id, "");
  assert.equal(draft.alias, "");
  assert.equal(draft.label, "");
  assert.equal(draft.readOnlyMode, true);

  const html = renderToStaticMarkup(
    React.createElement(mod.SshDrawer, {
      open: true,
      onClose: () => {},
      profiles: [],
      activeProfileId: null,
      onSelectProfile: () => {},
      onSaveProfile: async () => {},
      onDeleteProfile: async () => {},
      onConnectProfile: async () => {},
      onDisconnectProfile: async () => {},
      onExecuteCommand: async () => null,
      onFetchOffloadedRef: async () => null,
    }),
  );
  assert.doesNotMatch(html, /staging-01|10\.0\.14\.25|prod-app-01|10\.0\.14\.22/);
});

test("[T-04] browser panel removes user-facing Test HITL debug button and i18n keys", async () => {
  const [{ en }, { zhCN }, { zhTW }, browserMod] = await Promise.all([
    bundleAndImport(outDir, "src/core/i18n/en.ts", "i18n-en-t04.mjs"),
    bundleAndImport(outDir, "src/core/i18n/zh-CN.ts", "i18n-zhcn-t04.mjs"),
    bundleAndImport(outDir, "src/core/i18n/zh-TW.ts", "i18n-zhtw-t04.mjs"),
    bundleAndImport(outDir, "src/features/browser/BrowserPane.tsx", "BrowserPane-t04.mjs"),
  ]);

  for (const [locale, dict] of [
    ["en", en],
    ["zh-CN", zhCN],
    ["zh-TW", zhTW],
  ]) {
    assert.equal(
      "browser.testHitl" in dict,
      false,
      `${locale} must remove browser.testHitl`,
    );
    for (const [k, v] of Object.entries(dict)) {
      assert.doesNotMatch(
        v,
        /Test HITL|测试审批|測試核准/,
        `${locale}.${k} must not retain removed Test HITL label`,
      );
    }
  }

  const html = renderToStaticMarkup(
    React.createElement(browserMod.BrowserPane, {
      visible: true,
      spaces: [],
      activeSpaceId: null,
      onSelectSpace: () => {},
      onAllocateSpace: async () => {},
      onReleaseSpace: async () => {},
      onRunBrowserActions: async () => null,
      lastExecResult: null,
      draft: { url: null, selector: "" },
      onDraftChange: () => {},
    }),
  );
  assert.doesNotMatch(html, /Test HITL|cs_test_demo/);
});

test("[T-05] browser panel removes hardcoded default URL and blocks running with empty URL", async () => {
  const [splitMod, browserMod] = await Promise.all([
    bundleAndImport(outDir, "src/app/SplitWorkspace.tsx", "SplitWorkspace.mjs"),
    bundleAndImport(outDir, "src/features/browser/BrowserPane.tsx", "BrowserPane-t05.mjs"),
  ]);
  assert.equal(splitMod.normalizeBrowserUrlInput(undefined), "");
  assert.equal(splitMod.normalizeBrowserUrlInput("about:blank"), "");
  assert.equal(
    splitMod.normalizeBrowserUrlInput("  https://example.org/docs  "),
    "https://example.org/docs",
  );
  assert.equal(splitMod.buildManualBrowserActions("", ""), null);
  assert.equal(splitMod.buildManualBrowserActions("   ", "#submit"), null);
  assert.deepEqual(
    splitMod.buildManualBrowserActions("https://example.org", ""),
    [
      { type: "navigate", url: "https://example.org" },
      { type: "snapshot", max_chars: 2400 },
    ],
  );

  const html = renderToStaticMarkup(
    React.createElement(browserMod.BrowserPane, {
      visible: true,
      spaces: [],
      activeSpaceId: null,
      onSelectSpace: () => {},
      onAllocateSpace: async () => {},
      onReleaseSpace: async () => {},
      onRunBrowserActions: async () => null,
      lastExecResult: null,
      draft: { url: null, selector: "" },
      onDraftChange: () => {},
    }),
  );
  assert.doesNotMatch(html, /docs\.tauri\.app/);
});

test("[D-10] SSH command input blocks repeated/concurrent Enter executions until in-flight run finishes", async () => {
  const mod = await bundleAndImport(
    outDir,
    "src/features/ssh/SshDrawer.tsx",
    "SshDrawerD10.mjs",
  );

  assert.equal(
    typeof mod.shouldTriggerSshCommandOnKeyDown,
    "function",
    "SshDrawer must export shouldTriggerSshCommandOnKeyDown",
  );
  assert.equal(
    typeof mod.executeWithInFlightLock,
    "function",
    "SshDrawer must export executeWithInFlightLock",
  );

  // Keydown guard: allows single non-IME Enter when idle, blocks repeat/busy/IME
  assert.equal(
    mod.shouldTriggerSshCommandOnKeyDown(
      { key: "Enter", repeat: false, isComposing: false, keyCode: 13 },
      false,
    ),
    true,
  );
  assert.equal(
    mod.shouldTriggerSshCommandOnKeyDown(
      { key: "Enter", repeat: true, isComposing: false, keyCode: 13 },
      false,
    ),
    false,
  );
  assert.equal(
    mod.shouldTriggerSshCommandOnKeyDown(
      { key: "Enter", repeat: false, isComposing: false, keyCode: 13 },
      true,
    ),
    false,
  );
  assert.equal(
    mod.shouldTriggerSshCommandOnKeyDown(
      { key: "Enter", repeat: false, nativeEvent: { isComposing: false, keyCode: 229 } },
      false,
    ),
    false,
  );

  // Synchronous in-flight lock: rapid same-tick double/triple triggers only run once
  const lockRef = { current: false };
  let execCount = 0;
  let releaseFirst;
  const firstPromise = new Promise((resolve) => {
    releaseFirst = resolve;
  });

  const p1 = mod.executeWithInFlightLock(lockRef, async () => {
    execCount += 1;
    await firstPromise;
    return "ok-1";
  });
  const p2 = mod.executeWithInFlightLock(lockRef, async () => {
    execCount += 1;
    return "ok-2";
  });
  const p3 = mod.executeWithInFlightLock(lockRef, async () => {
    execCount += 1;
    return "ok-3";
  });

  assert.equal(execCount, 1, "concurrent triggers must not invoke remote command twice");
  assert.deepEqual(await p2, { skipped: true });
  assert.deepEqual(await p3, { skipped: true });

  releaseFirst();
  assert.deepEqual(await p1, { skipped: false, value: "ok-1" });
  assert.equal(lockRef.current, false, "lock must release after completion");

  // Lock must also release when the remote command rejects
  await assert.rejects(
    () =>
      mod.executeWithInFlightLock(lockRef, async () => {
        throw new Error("ssh failed");
      }),
    /ssh failed/,
  );
  assert.equal(lockRef.current, false, "lock must release after failure");

  const nextRun = await mod.executeWithInFlightLock(lockRef, async () => {
    execCount += 1;
    return "ok-after-error";
  });
  assert.deepEqual(nextRun, { skipped: false, value: "ok-after-error" });
  assert.equal(execCount, 2);
});

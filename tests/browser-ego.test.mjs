import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const outDir = scratchDir("stage5-ego");

async function loadTsModule(entryRelPath, outFileName) {
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: path.resolve(entryRelPath),
        output: { format: "es", entryFileNames: outFileName },
      },
    },
  });
  return importBuiltFile(path.join(outDir, outFileName));
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[U-16] browser action control switches to active Stop button while running or space is busy", async () => {
  const { resolveBrowserActionControl, cancelActiveBrowserSpace } =
    await loadTsModule("src/features/browser/browserLogic.ts", "browserLogic.mjs");

  // Idle without URL -> disabled Run
  assert.deepEqual(
    resolveBrowserActionControl({
      hasActiveSpace: true,
      runningBrowser: false,
      cancelling: false,
      spaceStatus: "idle",
      hasUrl: false,
    }),
    { mode: "run", disabled: true },
  );

  // Idle with URL -> enabled Run
  assert.deepEqual(
    resolveBrowserActionControl({
      hasActiveSpace: true,
      runningBrowser: false,
      cancelling: false,
      spaceStatus: "idle",
      hasUrl: true,
    }),
    { mode: "run", disabled: false },
  );

  // Local manual run in-flight -> active Stop button (NOT disabled!)
  assert.deepEqual(
    resolveBrowserActionControl({
      hasActiveSpace: true,
      runningBrowser: true,
      cancelling: false,
      spaceStatus: "busy",
      hasUrl: true,
    }),
    { mode: "stop", disabled: false },
  );

  // Agent-driven busy space even without local runningBrowser -> active Stop button
  assert.deepEqual(
    resolveBrowserActionControl({
      hasActiveSpace: true,
      runningBrowser: false,
      cancelling: false,
      spaceStatus: "busy",
      hasUrl: false,
    }),
    { mode: "stop", disabled: false },
  );

  // While cancel IPC is in-flight -> Stop button disabled to prevent duplicate clicks
  assert.deepEqual(
    resolveBrowserActionControl({
      hasActiveSpace: true,
      runningBrowser: true,
      cancelling: true,
      spaceStatus: "busy",
      hasUrl: true,
    }),
    { mode: "stop", disabled: true },
  );

  // Cancelling forwards trimmed spaceId to cancelBrowserExec
  const calls = [];
  const cancelled = await cancelActiveBrowserSpace(
    "  space-42  ",
    async (id) => {
      calls.push(id);
      return true;
    },
  );
  assert.equal(cancelled, true);
  assert.deepEqual(calls, ["space-42"]);
  assert.equal(
    await cancelActiveBrowserSpace("   ", async () => true),
    false,
  );
});

test("[U-16] ego lite unavailability detector, profile selector helpers, and site permission revocation", async () => {
  const {
    isEgoUnavailableError,
    formatProfileOptionLabel,
    pickDefaultProfileId,
    removeRevokedOrigin,
  } = await loadTsModule(
    "src/features/browser/browserLogic.ts",
    "browserLogic2.mjs",
  );

  assert.equal(
    isEgoUnavailableError(
      new Error("ego-browser binary not found (checked EGO_BROWSER_BIN)"),
    ),
    true,
  );
  assert.equal(
    isEgoUnavailableError("Configured ego-browser binary does not exist: /x"),
    true,
  );
  assert.equal(
    isEgoUnavailableError("ego-browser execution failed (daemon unavailable)"),
    true,
  );
  assert.equal(
    isEgoUnavailableError(new Error("Selector #submit not found")),
    false,
  );

  const profiles = [
    { id: "p-work", name: "Work", isDefault: false },
    { id: "p-clean", name: "Clean Automation", isDefault: true },
  ];
  assert.equal(pickDefaultProfileId(profiles, ""), "p-clean");
  assert.equal(pickDefaultProfileId(profiles, "p-work"), "p-work");
  assert.equal(pickDefaultProfileId(profiles, "missing-id"), "p-clean");
  assert.equal(
    formatProfileOptionLabel(profiles[1], (n) => `${n} (default)`),
    "Clean Automation (default)",
  );
  assert.equal(
    formatProfileOptionLabel(profiles[0], (n) => `${n} (default)`),
    "Work",
  );

  const remaining = removeRevokedOrigin(
    [
      {
        conversationId: "c1",
        origin: "https://a.example",
        grantedAt: "2026-01-01T00:00:00Z",
      },
      {
        conversationId: "c1",
        origin: "https://b.example",
        grantedAt: "2026-01-01T00:00:00Z",
      },
    ],
    "https://a.example",
  );
  assert.deepEqual(
    remaining.map((r) => r.origin),
    ["https://b.example"],
  );
});

test("[U-16] merged browser.ego.* trilingual dictionary has complete parity and zero deprecated internal terms", async () => {
  const { en } = await loadTsModule("src/core/i18n/en.ts", "i18n-en-ego.mjs");
  const { zhCN } = await loadTsModule(
    "src/core/i18n/zh-CN.ts",
    "i18n-zhcn-ego.mjs",
  );
  const { zhTW } = await loadTsModule(
    "src/core/i18n/zh-TW.ts",
    "i18n-zhtw-ego.mjs",
  );

  const egoKeys = Object.keys(en)
    .filter((k) => k.startsWith("browser.ego."))
    .sort();
  assert.ok(egoKeys.length >= 18);

  const forbidden = /\b(harness|hitl|offload|prism)\b/i;
  for (const [locale, dict] of [
    ["en", en],
    ["zh-CN", zhCN],
    ["zh-TW", zhTW],
  ]) {
    for (const key of egoKeys) {
      const value = dict[key];
      assert.equal(typeof value, "string", `${locale}.${key} must exist`);
      assert.ok(value.trim().length > 0, `${locale}.${key} must be non-empty`);
      assert.equal(
        forbidden.test(value),
        false,
        `${locale}.${key} must not contain deprecated internal terms: ${value}`,
      );
    }
  }

  assert.equal(
    zhCN["browser.ego.sitePermissionsTitle"].replace("{count}", "2"),
    "已允许访问的站点（2）",
  );
});

test("[U-16] BrowserPane renders active/empty ego lite controls and transport exposes browser lifecycle IPC commands", async () => {
  const [paneMod, i18nMod, transportMod] = await Promise.all([
    loadTsModule("src/features/browser/BrowserPane.tsx", "BrowserPane.mjs"),
    loadTsModule("src/core/i18n/index.ts", "i18n-browser-pane.mjs"),
    loadTsModule("src/core/transport/index.ts", "transport-browser-pane.mjs"),
  ]);

  assert.equal(typeof transportMod.ipc.cancelBrowserExec, "function");
  assert.equal(typeof transportMod.ipc.listBrowserProfiles, "function");
  assert.equal(typeof transportMod.ipc.revokeSitePermission, "function");

  const activeSpace = {
    spaceId: "sp-1",
    conversationId: "conv-1",
    status: "busy",
    currentUrl: "https://example.com",
    currentTitle: "Example",
    lastError: null,
    activeControl: "agent",
    profileId: "default",
    updatedAt: "2026-12-01T00:00:00Z",
  };
  const html = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(paneMod.BrowserPane, {
        visible: true,
        spaces: [activeSpace],
        activeSpaceId: "sp-1",
        onSelectSpace: () => {},
        onAllocateSpace: async () => {},
        onReleaseSpace: async () => {},
        onRunBrowserActions: async () => null,
        lastExecResult: null,
        draft: { url: null, selector: "" },
        onDraftChange: () => {},
      }),
    ),
  );
  assert.ok(html.length > 0, "BrowserPane must render markup for active space");
  assert.ok(
    html.includes("sp-1") || html.includes("https://example.com"),
    "BrowserPane rendered markup must reflect active space state",
  );
});

// EGO-READY-01 uses the real shared error mapper and dictionaries, not a replacement UI.
test("[EGO-READY-01] onboarding and unavailable runtime errors provide distinct trilingual recovery", async () => {
  const { describeAppError } = await loadTsModule("src/core/errors/index.ts", "ego-runtime-errors.mjs");
  const { createTranslator } = await loadTsModule("src/core/i18n/index.ts", "ego-runtime-i18n.mjs");
  const { isEgoUnavailableError } = await loadTsModule("src/features/browser/browserLogic.ts", "ego-runtime-logic.mjs");
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = createTranslator(locale);
    const views = ["BRW-051", "BRW-052"].map((code) => {
      const error = { code, class: "user_fixable", message: "runtime unavailable", detail: "runtime unavailable", causes: [] };
      assert.equal(isEgoUnavailableError(error), true);
      return describeAppError(error, t);
    });
    assert.notEqual(views[0].summary, views[1].summary, `${locale}: onboarding differs from unavailable service`);
    assert.notEqual(views[0].nextStep, views[1].nextStep, `${locale}: recovery must explain the actual step`);
    assert.match(views[0].summary + views[0].nextStep, /onboarding|首次引导|首次引導/);
  }
});

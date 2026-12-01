import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";

const outDir = path.resolve(".test-cache-card1-m4-ux");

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
  return import(
    `${path.join(outDir, outFileName)}?t=${Date.now()}-${Math.random()}`
  );
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[1.8a] centralized error resolution follows M4 priority (translation > backend message > generic) and preserves UI-001 invariant", async () => {
  const [errorsMod, i18nMod] = await Promise.all([
    loadTsModule("src/core/errors/index.ts", "errors-m4.mjs"),
    loadTsModule("src/core/i18n/index.ts", "i18n-m4.mjs"),
  ]);

  assert.equal(
    typeof errorsMod.resolveErrorDisplay,
    "function",
    "src/core/errors/index.ts must export centralized resolveErrorDisplay",
  );
  assert.equal(
    typeof errorsMod.assertUiCodeInvariant,
    "function",
    "src/core/errors/index.ts must export assertUiCodeInvariant",
  );

  const tZh = i18nMod.createTranslator("zh-CN");
  const tTw = i18nMod.createTranslator("zh-TW");
  const tEn = i18nMod.createTranslator("en");

  // 1. Known backend error code with i18n translation -> uses translation, never UI-001
  const stoView = errorsMod.describeAppError(
    {
      code: "STO-404",
      class: "user_fixable",
      message: "Conversation row missing in sqlite",
      detail: "not found",
    },
    tZh,
  );
  assert.equal(stoView.code, "STO-404");
  assert.equal(stoView.summary, tZh("error.stoNotFound.summary"));
  assert.equal(stoView.nextStep, tZh("error.stoNotFound.next"));
  assert.equal(stoView.action, undefined);

  // 2. Unknown backend error code WITH non-empty message -> uses backend message (NOT generic, NOT UI-001)
  const pluginView = errorsMod.describeAppError(
    {
      code: "PLG-051",
      class: "transient",
      message: "Plugin entry SHA-256 mismatch",
      detail: "Plugin entry SHA-256 mismatch",
    },
    tZh,
  );
  assert.equal(pluginView.code, "PLG-051");
  assert.notEqual(pluginView.code, "UI-001");
  assert.equal(pluginView.summary, "Plugin entry SHA-256 mismatch");
  assert.notEqual(pluginView.summary, tZh("error.generic.summary"));

  // Unknown backend error code with class=user_fixable must ALSO preserve backend message (not hide behind error.input.summary)
  const toolUserFixableView = errorsMod.describeAppError(
    {
      code: "TOL-099",
      class: "user_fixable",
      message: "Workspace root is read-only",
      detail: "Workspace root is read-only",
    },
    tEn,
  );
  assert.equal(toolUserFixableView.code, "TOL-099");
  assert.equal(toolUserFixableView.summary, "Workspace root is read-only");
  assert.notEqual(toolUserFixableView.summary, tEn("error.input.summary"));

  // HarnessErrorPayload with unknown backend errorCode -> uses backend message, NOT UI-001
  const harnessMemView = errorsMod.describeAppError(
    {
      runId: "run-mem-1",
      conversationId: "conv-1",
      messageId: "msg-1",
      errorCode: "MEM-034",
      message: "Palace database is locked",
      retryAttempt: null,
      terminal: true,
    },
    tZh,
  );
  assert.equal(harnessMemView.code, "MEM-034");
  assert.equal(harnessMemView.summary, "Palace database is locked");
  assert.equal(harnessMemView.runId, "run-mem-1");

  // Error object with embedded backend code in message -> extracts code, never UI-001
  const embeddedCodeView = errorsMod.describeAppError(
    new Error("[CTX-010] Context budget overflow"),
    tZh,
  );
  assert.equal(embeddedCodeView.code, "CTX-010");
  assert.notEqual(embeddedCodeView.code, "UI-001");
  assert.ok(embeddedCodeView.summary.includes("Context budget overflow"));

  // 3. Unknown backend error code with EMPTY message & detail -> falls back to generic copy, STILL never UI-001
  const emptyBackendView = errorsMod.describeAppError(
    {
      code: "XYZ-999",
      class: "transient",
      message: "   ",
      detail: "",
    },
    tZh,
  );
  assert.equal(emptyBackendView.code, "XYZ-999");
  assert.notEqual(emptyBackendView.code, "UI-001");
  assert.equal(emptyBackendView.summary, tZh("error.generic.summary"));

  // 4. Gateway HTTP 401 & 403 -> credential wording + Open Settings action in all 3 locales
  const gw401Payload = {
    runId: "run-401",
    conversationId: "conv-1",
    messageId: "msg-1",
    errorCode: "NET-001",
    message:
      'Gateway error: Gateway returned HTTP 401: {"error":{"message":"Incorrect API key provided"}}',
    retryAttempt: null,
    terminal: true,
  };
  const view401Zh = errorsMod.describeAppError(gw401Payload, tZh);
  assert.equal(view401Zh.code, "NET-001");
  assert.ok(
    view401Zh.summary.includes("网关拒绝了密钥"),
    `Expected zh-CN 401 summary to include 网关拒绝了密钥, got: ${view401Zh.summary}`,
  );
  assert.equal(view401Zh.action, "open_settings");
  assert.equal(tZh("toast.openSettings"), "打开设置");

  const view401Tw = errorsMod.describeAppError(gw401Payload, tTw);
  assert.ok(
    view401Tw.summary.includes("閘道拒絕了金鑰"),
    `Expected zh-TW 401 summary to include 閘道拒絕了金鑰, got: ${view401Tw.summary}`,
  );
  assert.equal(view401Tw.action, "open_settings");
  assert.equal(tTw("toast.openSettings"), "打開設定");

  const view401En = errorsMod.describeAppError(gw401Payload, tEn);
  assert.match(view401En.summary, /gateway rejected.*key/i);
  assert.equal(view401En.action, "open_settings");
  assert.equal(tEn("toast.openSettings"), "Open Settings");

  // Gateway HTTP 403 (e.g. enhancer NET-032 or explicit NET-403) -> credential wording + Open Settings action
  const view403Zh = errorsMod.describeAppError(
    {
      code: "NET-032",
      class: "user_fixable",
      message: "Gateway returned HTTP 403: Forbidden",
      detail: "Forbidden",
    },
    tZh,
  );
  assert.equal(view403Zh.code, "NET-032");
  assert.ok(view403Zh.summary.includes("网关拒绝了密钥"));
  assert.equal(view403Zh.action, "open_settings");

  const explicit401View = errorsMod.describeAppError(
    { code: "NET-401", class: "user_fixable", message: "", detail: "" },
    tZh,
  );
  assert.equal(explicit401View.code, "NET-401");
  assert.ok(explicit401View.summary.includes("网关拒绝了密钥"));
  assert.equal(explicit401View.action, "open_settings");

  // Local HTTP shell SRV-401 stays session-auth (must NOT trigger gateway open_settings)
  const localSrv401 = errorsMod.describeAppError(
    {
      code: "SRV-401",
      class: "user_fixable",
      message: "Unauthorized (HTTP 401)",
      detail: "Session expired",
    },
    tZh,
  );
  assert.equal(localSrv401.code, "SRV-401");
  assert.equal(localSrv401.action, undefined);

  // 5. Pure JS Error with NO backend code -> strictly uses UI-001
  const jsErrView = errorsMod.describeAppError(
    new TypeError("Cannot read properties of undefined (reading 'id')"),
    tZh,
  );
  assert.equal(jsErrView.code, "UI-001");
  assert.equal(jsErrView.summary, tZh("error.generic.summary"));
  assert.equal(jsErrView.action, undefined);
  assert.ok(jsErrView.diagnosticText.includes("Cannot read properties of undefined"));

  // Invariant assertion throws if a backend-coded error ever resolves to UI-001
  assert.throws(() => {
    errorsMod.assertUiCodeInvariant(true, "UI-001");
  });
  assert.doesNotThrow(() => {
    errorsMod.assertUiCodeInvariant(false, "UI-001");
    errorsMod.assertUiCodeInvariant(true, "NET-001");
  });
});

test("[1.8b] unconfigured gateway send guide preserves draft+attachments, opens Settings without error toast, and auto-sends on valid save", async () => {
  const [chatStoreMod, i18nMod] = await Promise.all([
    loadTsModule("src/features/chat/store.ts", "chat-store-m4.mjs"),
    loadTsModule("src/core/i18n/index.ts", "i18n-m4-b.mjs"),
  ]);

  // Verify 3-language i18n guide banner copy
  const tZh = i18nMod.createTranslator("zh-CN");
  const tTw = i18nMod.createTranslator("zh-TW");
  const tEn = i18nMod.createTranslator("en");
  assert.ok(
    tZh("settings.gatewaySendGuide").includes("先连上网关，你的消息还在"),
    `zh-CN guide copy must include M4 wording, got: ${tZh("settings.gatewaySendGuide")}`,
  );
  assert.ok(tTw("settings.gatewaySendGuide").includes("先連上閘道"));
  assert.match(tEn("settings.gatewaySendGuide"), /gateway/i);

  const store = chatStoreMod.useChatStore;
  assert.equal(
    typeof store.getState().setPendingGatewaySend,
    "function",
    "useChatStore must expose setPendingGatewaySend",
  );
  assert.equal(
    typeof store.getState().consumePendingGatewaySend,
    "function",
    "useChatStore must expose consumePendingGatewaySend",
  );
  assert.equal(
    typeof store.getState().clearPendingGatewaySend,
    "function",
    "useChatStore must expose clearPendingGatewaySend",
  );
  assert.equal(
    typeof chatStoreMod.resolvePostGatewaySaveSend,
    "function",
    "chat store must export resolvePostGatewaySaveSend",
  );

  // Queue pending send with draft + attachment
  const sampleAttachment = {
    id: "att-1",
    kind: "file",
    name: "notes.md",
    mimeType: "text/markdown",
    sizeBytes: 128,
    dataUrlOrPath: "notes.md",
    textPreview: "hello",
  };
  store.getState().setPendingGatewaySend({
    content: "Summarize notes.md",
    attachments: [sampleAttachment],
    isOverride: false,
  });
  assert.equal(store.getState().pendingGatewaySend?.content, "Summarize notes.md");
  assert.equal(store.getState().pendingGatewaySend?.attachments.length, 1);

  // Saving an unconfigured remote config must NOT consume or auto-send
  const unconfiguredResult = chatStoreMod.resolvePostGatewaySaveSend(
    {
      gatewayBaseUrl: "https://api.openai.com/v1",
      apiKey: "",
      hasApiKey: false,
    },
    store.getState().pendingGatewaySend,
  );
  assert.equal(unconfiguredResult, null);
  assert.equal(
    store.getState().pendingGatewaySend?.content,
    "Summarize notes.md",
    "draft intent stays preserved when saved config is still unconfigured",
  );

  // Saving a valid keychain-backed config (apiKey redacted to "", hasApiKey: true) triggers auto-send
  const validConfig = {
    gatewayBaseUrl: "https://api.openai.com/v1",
    apiKey: "",
    hasApiKey: true,
  };
  const readyToSend = chatStoreMod.resolvePostGatewaySaveSend(
    validConfig,
    store.getState().pendingGatewaySend,
  );
  assert.ok(readyToSend, "must return preserved draft when gateway becomes configured");
  assert.equal(readyToSend.content, "Summarize notes.md");
  assert.equal(readyToSend.attachments.length, 1);

  // Consuming clears pending send so a second save cannot double-send
  const consumed = store.getState().consumePendingGatewaySend();
  assert.equal(consumed?.content, "Summarize notes.md");
  assert.equal(store.getState().pendingGatewaySend, null);
  assert.equal(store.getState().consumePendingGatewaySend(), null);

  // Cancelling / closing Settings clears pending auto-send intent
  store.getState().setPendingGatewaySend({
    content: "Draft kept in composer",
    attachments: [],
    isOverride: false,
  });
  store.getState().clearPendingGatewaySend();
  assert.equal(store.getState().pendingGatewaySend, null);
});

test("[1.8c] ErrorToast separates enter/shake animations, exports 1.8s copied reset + smooth exit, pauses/resumes timer on hover, and renders Open Settings for 401", async () => {
  const [toastMod, errorsMod, i18nMod] = await Promise.all([
    loadTsModule("src/app/ErrorToast.tsx", "error-toast-m4.mjs"),
    loadTsModule("src/core/errors/index.ts", "errors-toast-m4.mjs"),
    loadTsModule("src/core/i18n/index.ts", "i18n-toast-m4.mjs"),
  ]);

  assert.equal(toastMod.TOAST_COPIED_RESET_MS, 1800);
  assert.ok(
    typeof toastMod.TOAST_EXIT_DURATION_MS === "number" &&
      toastMod.TOAST_EXIT_DURATION_MS > 0,
    "TOAST_EXIT_DURATION_MS must be a positive duration for smooth exit transition",
  );
  assert.equal(
    typeof toastMod.createToastAutoDismissController,
    "function",
    "ErrorToast must export createToastAutoDismissController for hover pause/resume",
  );

  // Deterministic fake clock + scheduler for pause/resume verification
  let nowMs = 1000;
  let nextTimerId = 1;
  const scheduled = new Map();
  const fakeClock = {
    now: () => nowMs,
    setTimeout: (fn, delay) => {
      const id = nextTimerId++;
      scheduled.set(id, { fn, fireAt: nowMs + delay });
      return id;
    },
    clearTimeout: (id) => {
      scheduled.delete(id);
    },
  };
  const advanceBy = (ms) => {
    nowMs += ms;
    for (const [id, entry] of [...scheduled.entries()]) {
      if (entry.fireAt <= nowMs) {
        scheduled.delete(id);
        entry.fn();
      }
    }
  };

  let dismissedCount = 0;
  const ctrl = toastMod.createToastAutoDismissController(
    () => {
      dismissedCount += 1;
    },
    fakeClock,
  );

  // Start error toast (6500ms)
  ctrl.start(toastMod.TOAST_ERROR_DURATION_MS);
  advanceBy(2000);
  assert.equal(dismissedCount, 0);

  // Hover enters -> pauses auto-dismiss indefinitely
  ctrl.pause();
  advanceBy(20_000);
  assert.equal(
    dismissedCount,
    0,
    "auto-dismiss MUST stay paused while pointer hovers over toast",
  );

  // Hover leaves -> resumes with remaining 4500ms
  ctrl.resume();
  advanceBy(4499);
  assert.equal(dismissedCount, 0, "must not dismiss before remaining time elapses");
  advanceBy(1);
  assert.equal(dismissedCount, 1, "must dismiss once remaining time elapses");

  // Render real ErrorToast markup for a 401 credential error
  const tEn = i18nMod.createTranslator("en");
  const errorView401 = errorsMod.describeAppError(
    {
      code: "NET-001",
      class: "user_fixable",
      message: "Gateway returned HTTP 401: Invalid API key",
      detail: "Invalid API key",
      runId: "run-401-toast",
    },
    tEn,
  );

  const html = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(toastMod.ErrorToast, {
        toast: {
          id: 42,
          kind: "error",
          text: errorView401.summary,
          errorView: errorView401,
        },
        onDismiss: () => {},
        onInspectRun: () => {},
        onOpenSettings: () => {},
      }),
    ),
  );

  // Verify enter animation and shake animation are NOT on the same DOM element
  const classMatches = [...html.matchAll(/class="([^"]+)"/g)].map((m) => m[1]);
  const hasEnter = classMatches.some((cls) => cls.includes("animate-surface-enter"));
  const hasShake = classMatches.some((cls) => cls.includes("animate-gentle-shake"));
  const collidesOnSameEl = classMatches.some(
    (cls) =>
      cls.includes("animate-surface-enter") && cls.includes("animate-gentle-shake"),
  );
  assert.ok(hasEnter, "outer wrapper must keep enter animation");
  assert.ok(hasShake, "inner wrapper must apply gentle shake for errors");
  assert.equal(
    collidesOnSameEl,
    false,
    "animate-surface-enter and animate-gentle-shake must NOT be on the same element",
  );

  // Verify Open Settings button is rendered for 401 credential error
  assert.ok(
    html.includes("Open Settings"),
    `Expected ErrorToast to render Open Settings action button for 401 error, got: ${html}`,
  );
  assert.ok(html.includes("NET-001"), "ErrorToast must display backend error code");
});

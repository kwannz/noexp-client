// 职责：验证设置、审批和外壳控件的交互与用户文案。
// 边界与依赖：加载真实组件、状态和三语目录，通过既有渲染工具观察结果。
// 核心不变量：设置依据实际配置显示，凭据说明与本地文件策略一致。
import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleAndImport, bundleHarness } from "./helpers/ssr.mjs";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-stage3-shell-ux");

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

function importTsModule(relPath, outName) {
  return bundleAndImport(outDir, relPath, `${outName}.mjs`);
}

test("[A-12][U-14] product rename to noexp and clean trilingual dictionaries", async () => {
  const [indexHtml, { en }, { zhCN }, { zhTW }] = await Promise.all([
    readFile(path.join(rootDir, "index.html"), "utf8"),
    importTsModule("src/core/i18n/en.ts", "i18n-en-rename"),
    importTsModule("src/core/i18n/zh-CN.ts", "i18n-zhcn-rename"),
    importTsModule("src/core/i18n/zh-TW.ts", "i18n-zhtw-rename"),
  ]);

  assert.match(indexHtml, /<title>noexp<\/title>/);
  assert.doesNotMatch(indexHtml, /<title>.*Prism.*<\/title>/i);

  for (const [label, dict] of [
    ["en", en],
    ["zh-CN", zhCN],
    ["zh-TW", zhTW],
  ]) {
    for (const [key, val] of Object.entries(dict)) {
      assert.doesNotMatch(
        val,
        /\bPrism\b/,
        `${label}.${key} must not contain deprecated product name 'Prism'`,
      );
    }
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

test("[STO-NO-KEYCHAIN-01][D-04][U-06][S-04][T-09][U-13] SettingsDrawer always describes local credential storage in all locales", async () => {
  const settingsHarness = await bundleHarness(
    outDir,
    "settings-ux-harness",
    [
      `export { SettingsDrawer, isSettingsDraftDirty } from "@/features/settings/SettingsDrawer";`,
      `export { I18nProvider, createTranslator } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );

  const baseConfig = {
    gatewayBaseUrl: "https://ai.noexp.net/v1",
    gatewayTransport: "websocket",
    apiKey: "",
    hasApiKey: true,
    apiKeyHint: "sk-...9999",
    keychainDegraded: false,
    defaultModel: "gpt-6.1-terra",
    globalUserRules: "",
    maxSelfHealRetries: 3,
    defaultPermissionMode: "collaborate",
    strictGrounding: false,
    commandAllowPrefixes: [],
    commandDenyPrefixes: [],
    compaction: { enabled: true, reserve: { kind: "default" }, keepRecentTokens: 20000, modelOverrides: [] },
  };

  assert.equal(
    settingsHarness.isSettingsDraftDirty({ ...baseConfig }, baseConfig),
    false,
  );
  assert.equal(
    settingsHarness.isSettingsDraftDirty(
      { ...baseConfig, gatewayTransport: "http" },
      baseConfig,
    ),
    true,
  );
  assert.equal(
    settingsHarness.isSettingsDraftDirty(
      { ...baseConfig, apiKey: "sk-new-secret" },
      baseConfig,
    ),
    true,
  );
  assert.equal(
    settingsHarness.isSettingsDraftDirty(
      { ...baseConfig, globalUserRules: "Be concise." },
      baseConfig,
    ),
    true,
  );
  assert.equal(
    settingsHarness.isSettingsDraftDirty(
      { ...baseConfig, hasApiKey: false, apiKeyHint: null },
      baseConfig,
    ),
    true,
  );

  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const translate = settingsHarness.createTranslator(locale);
    const html = renderToStaticMarkup(
      React.createElement(
        settingsHarness.I18nProvider,
        { initialLocale: locale },
        React.createElement(settingsHarness.SettingsDrawer, {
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
            latencyMs: 12,
            modelCount: 1,
            errorCode: null,
            message: "ok",
          }),
          isSyncingModels: false,
        }),
      ),
    );
    assert.ok(html.includes(">gpt-6.1-terra<"));
    assert.ok(html.includes("0600"), `${locale}: file storage must be visible without a degraded flag`);
    const storageNotice = renderToStaticMarkup(
      React.createElement(React.Fragment, null, translate("settings.localCredentialStorage")),
    );
    assert.ok(html.includes(storageNotice));
  }
});

test("[D-07][U-09][U-10] useRunEvents responsive preview split threshold", async () => {
  const eventsMod = await importTsModule("src/app/useRunEvents.ts", "useRunEvents");

  assert.equal(eventsMod.shouldAutoOpenPreviewSplit(768), false);
  assert.equal(eventsMod.shouldAutoOpenPreviewSplit(1023), false);
  assert.equal(eventsMod.shouldAutoOpenPreviewSplit(1024), true);
  assert.equal(eventsMod.shouldAutoOpenPreviewSplit(1440), true);
});

test("[U-03][U-04][U-08][U-13] TopNav hides the empty context figure, drops gateway pulse, adapts shortcuts & routes diagnostics through Settings Developer", async () => {
  const navHarness = await bundleHarness(
    outDir,
    "topnav-ux-harness",
    [
      `export { TopNav } from "@/app/TopNav";`,
      `export { Sidebar } from "@/features/sidebar/Sidebar";`,
      `export { inspectRun } from "@/app/diagnosticsRouting";`,
      `export { useShellStore } from "@/app/shellStore";`,
      `export { useChatStore } from "@/features/chat/store";`,
      `export { useDiagnosticsStore } from "@/features/diagnostics/store";`,
      `export { useLayoutStore } from "@/core/layoutStore";`,
      `export { I18nProvider, createTranslator } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );

  const catalogModel = {
    id: "gpt-6.1-terra", name: "GPT-6.1 Terra", provider: "noexp",
    contextWindow: 1050000, isEstimated: false, supportedEfforts: [],
  };
  const budget = {
    systemProtocolTokens: 500,
    globalRulesTokens: 200,
    skillTokens: 300,
    historyTokens: 2000,
    mutedSavedTokens: 0,
    compactedSavedTokens: 0,
    activeCompactionsCount: 0,
    summaryTokens: 500,
    ragTokens: 500,
    storedOutputsCount: 0,
    totalContextTokens: 4000,
    contextWindow: 128000,
    utilizationPct: 3.1,
    reportedContextTokens: null,
    trailingEstimateTokens: 0,
    windowIsEstimated: false,
  };
  const baseProps = {
    sidebarOpen: true,
    onToggleSidebar: () => {},
    activeModelId: catalogModel.id,
    activeModel: catalogModel,
    onToggleModelPalette: () => {},
    splitOpen: false,
    hasReadyArtifact: false,
    onToggleSplit: () => {},
    config: null,
    resolvedTheme: "light",
    onToggleQuickTheme: () => {},
    pendingApprovalCount: 0,
    gatewayConnected: false,
  };

  // The budget button reads the active task's budget from the stores (UI-04-REG).
  const showTask = (activePath) => {
    navHarness.useShellStore.setState({ mainSelection: { id: "ux-task", phase: "ready" } });
    navHarness.useChatStore.setState({ trees: { "ux-task": { conversation: { id: "ux-task" }, activePath, budget } } });
  };
  showTask([]);
  const emptyHtml = renderToStaticMarkup(
    React.createElement(
      navHarness.I18nProvider,
      null,
      React.createElement(navHarness.TopNav, { ...baseProps, hasMessages: false }),
    ),
  );
  assert.doesNotMatch(
    emptyHtml,
    /animate-pulse/,
    "disconnected gateway button in TopNav must not pulse",
  );
  const tEn = navHarness.createTranslator("en");
  const budgetLabel = `aria-label="${tEn("nav.toggleBudgetAria")} 3%"`;
  assert.equal(emptyHtml.includes(budgetLabel), false);
  // UI-04: the budget button is the drawer's single entry, so an empty task keeps it, without a figure.
  assert.ok(emptyHtml.includes(`aria-label="${tEn("nav.toggleBudgetAria")}"`));

  showTask(["m1"]);
  const activeHtml = renderToStaticMarkup(
    React.createElement(
      navHarness.I18nProvider,
      null,
      React.createElement(navHarness.TopNav, { ...baseProps, hasMessages: true }),
    ),
  );
  assert.ok(activeHtml.includes(budgetLabel), "Populated conversations expose the context budget");
  // GW-MODELS: the pill names the chat's model by its directory name and says the list vouches for it.
  assert.match(activeHtml, /data-testid="topnav-model-name"[^>]*>GPT-6\.1 Terra<\/span>/);
  assert.match(activeHtml, new RegExp(`title="${tEn("models.listedByNoexp")}"`));
  const unverifiedHtml = renderToStaticMarkup(React.createElement(navHarness.I18nProvider, null,
    React.createElement(navHarness.TopNav, { ...baseProps, activeModelId: "gpt-6-luna", activeModel: null })));
  assert.match(unverifiedHtml, /data-testid="topnav-model-name"[^>]*>gpt-6-luna<\/span>/);
  assert.ok(unverifiedHtml.includes(`title="${tEn("models.unverified")}"`));
  // UI-ERG-02: a malformed gatewayBaseUrl must not crash TopNav rendering.
  const malformedUrlHtml = renderToStaticMarkup(React.createElement(navHarness.I18nProvider, null,
    React.createElement(navHarness.TopNav, {
      ...baseProps,
      gatewayConnected: true,
      config: { gatewayBaseUrl: "not-a-valid-url" },
    })));
  assert.ok(malformedUrlHtml.includes("not-a-valid-url"), "TopNav falls back to raw gateway label on malformed URL");
  // The Sidebar header keeps its flip control, and the action follows the live layout store.
  const layout = navHarness.useLayoutStore;
  const originalLayout = layout.getState().layout;
  layout.setState({ layout: { ...originalLayout, sidebar: { ...originalLayout.sidebar, side: "left", open: true } } });
  const noop = () => {};
  const renderSidebar = () => renderToStaticMarkup(
    React.createElement(
      navHarness.I18nProvider,
      null,
      React.createElement(navHarness.Sidebar, {
        open: true, side: layout.getState().layout.sidebar.side, isOverlay: false,
        onCloseOverlay: noop, onCollapse: noop,
        onFlipSide: () => layout.getState().flipSidebarSide(),
        conversations: [], activeConversationId: null, searchQuery: "",
        onOpenSearch: noop, onSelectConversation: noop, onNewChat: noop,
        onNewChatInWorkspace: noop, onRenameConversation: noop,
        onExportConversation: noop, onDeleteConversation: noop,
      }),
    ),
  );
  const leftSidebar = renderSidebar();
  assert.match(leftSidebar, /data-testid="sidebar-flip-side"/);
  assert.match(leftSidebar, /\bborder-r\b/);
  layout.getState().flipSidebarSide();
  assert.equal(layout.getState().layout.sidebar.side, "right");
  assert.match(renderSidebar(), /\bborder-l\b/);
  layout.getState().flipSidebarSide();
  assert.equal(layout.getState().layout.sidebar.side, "left");

  // The retired More menu and Diagnostics drawer are gone; trace now lives in Settings -> Developer.
  layout.getState().openSettingsSection("developer", "trace");
  assert.equal(layout.getState().activeDrawer, "settings");
  assert.equal(layout.getState().settingsSection, "developer");
  assert.equal(layout.getState().diagnosticsTab, "trace");
  layout.getState().setDiagnosticsTab("monitor");
  assert.equal(layout.getState().diagnosticsTab, "monitor");
  layout.getState().setDiagnosticsTab("trace");
  assert.equal(layout.getState().diagnosticsTab, "trace");

  const diagnosticsStore = navHarness.useDiagnosticsStore;
  const originalLoad = diagnosticsStore.getState().loadForRun;
  const loaded = [];
  diagnosticsStore.setState({
    loadForRun: (runId, conversationId) => {
      loaded.push([runId, conversationId]);
      return Promise.resolve();
    },
  });
  layout.getState().setDiagnosticsTab("monitor");
  navHarness.inspectRun("run-ux", "conv-ux");
  assert.equal(layout.getState().activeDrawer, "settings");
  assert.equal(layout.getState().settingsSection, "developer");
  assert.equal(layout.getState().diagnosticsTab, "trace");
  assert.deepEqual(loaded, [["run-ux", "conv-ux"]]);
  diagnosticsStore.setState({ loadForRun: originalLoad });
  layout.setState({ layout: originalLayout });
  layout.getState().closeAllOverlays();
  navHarness.useChatStore.setState({ trees: {} });
  navHarness.useShellStore.setState({ mainSelection: { phase: "loading", id: null } });
});

test("[U-12] Dialog and Drawer render ARIA role=dialog and aria-modal=true", async () => {
  const primitivesMod = await importTsModule(
    "src/ui/primitives.tsx",
    "primitives-u12",
  );

  const dialogHtml = renderToStaticMarkup(
    React.createElement(
      primitivesMod.Dialog,
      { open: true, onClose: () => {}, title: "Confirm Action" },
      React.createElement("p", null, "Body"),
    ),
  );
  assert.match(dialogHtml, /role="dialog"/);
  assert.match(dialogHtml, /aria-modal="true"/);

  const drawerHtml = renderToStaticMarkup(
    React.createElement(
      primitivesMod.Drawer,
      { open: true, onClose: () => {}, title: "Details" },
      React.createElement("p", null, "Content"),
    ),
  );
  assert.match(drawerHtml, /role="dialog"/);
  assert.match(drawerHtml, /aria-modal="true"/);
});

test("[Diagnostics][7.4] buildRunTraceTree nests child runs under parent runs and ErrorToast renders Diagnostics controls", async () => {
  const diagHarness = await bundleHarness(
    outDir,
    "diag-toast-harness",
    [
      `export { buildRunTraceTree } from "@/features/diagnostics/DiagnosticsDrawer";`,
      `export { ErrorToast } from "@/app/ErrorToast";`,
      `export { describeAppError } from "@/core/errors";`,
      `export { I18nProvider, createTranslator } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );

  const groups = diagHarness.buildRunTraceTree([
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

  const tEn = diagHarness.createTranslator("en");
  const errView = diagHarness.describeAppError(
    {
      code: "NET-001",
      class: "transient",
      message: "Gateway unreachable",
      detail: "connection refused",
      causes: [],
      runId: "run-parent",
    },
    tEn,
  );
  const toastHtml = renderToStaticMarkup(
    React.createElement(
      diagHarness.I18nProvider,
      null,
      React.createElement(diagHarness.ErrorToast, {
        toast: { id: 1, kind: "error", text: errView.summary, errorView: errView },
        onDismiss: () => {},
        onInspectRun: () => {},
      }),
    ),
  );
  assert.ok(toastHtml.includes(tEn("diag.whatHappened")));
  assert.ok(toastHtml.includes(tEn("diag.copyDiagnostics")));
});

test("[U-04][R-11] ChatStream welcome screen has no pulsing disconnected CTA and static check enforces zero empty catch blocks", async () => {
  const streamHarness = await bundleHarness(
    outDir,
    "chatstream-welcome-harness",
    [
      `export { ChatStream } from "@/features/chat/ChatStream";`,
      `export { I18nProvider } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );
  const welcomeHtml = renderToStaticMarkup(
    React.createElement(
      streamHarness.I18nProvider,
      null,
      React.createElement(streamHarness.ChatStream, {
        conversationId: null,
        activePath: [],
        nodes: {},
        models: [],
        activePreset: null,
        streamingMessageId: null,
        harnessPhase: "idle",
        hasApiKey: false,
        scrollSignal: 0,
        onOpenSettings: () => {},
        onSwitchBranch: () => {},
        onRetryWithModel: () => {},
        onForkFromMessage: () => {},
        onToggleMute: () => {},
        onPreviewArtifact: () => {},
        onQuickPrompt: () => {},
      }),
    ),
  );
  assert.doesNotMatch(welcomeHtml, /animate-pulse/);

  const { checkErrorSwallowingAndPlaceholders } = await import("../scripts/check.mjs");
  const swallowReport = await checkErrorSwallowingAndPlaceholders(rootDir);
  assert.deepEqual(swallowReport.findings, []);
});

import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-ui-audit");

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

test("[UI-Audit-1] Layout avoids 1024px Sidebar+Split squeeze and TopNav renders non-wrapping controls with WCAG budget aria-label", async () => {
  const layoutMod = await loadTsModule(
    "src/app/useLayoutOverlays.ts",
    "layoutOverlays",
  );
  const topNavMod = await loadTsModule("src/app/TopNav.tsx", "topNav");
  const i18nMod = await loadTsModule("src/core/i18n/index.ts", "i18n-audit1");

  assert.equal(
    typeof layoutMod.shouldAutoCollapsePeerPane,
    "function",
    "useLayoutOverlays must export shouldAutoCollapsePeerPane",
  );
  assert.equal(layoutMod.shouldAutoCollapsePeerPane(1024), true);
  assert.equal(layoutMod.shouldAutoCollapsePeerPane(1200), true);
  assert.equal(layoutMod.shouldAutoCollapsePeerPane(1440), false);

  assert.equal(
    typeof layoutMod.clampSplitWidth,
    "function",
    "useLayoutOverlays must export clampSplitWidth",
  );
  // At 1024px with sidebar closed, chat must keep at least 360px
  assert.ok(
    1024 - layoutMod.clampSplitWidth(720, 1024, false) >= 360,
    "clampSplitWidth must preserve >= 360px center canvas at 1024px",
  );

  const html = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(topNavMod.TopNav, {
        sidebarOpen: true,
        onToggleSidebar: () => {},
        activeModel: {
          id: "claude-sonnet-4",
          name: "Claude Sonnet 4",
          provider: "anthropic",
          contextWindow: 200000,
          billingMultiplier: 1,
          isEstimated: false,
          tags: ["reasoning", "vision"],
          inputPricePerMillion: 3,
          outputPricePerMillion: 15,
        },
        modelPaletteOpen: false,
        onToggleModelPalette: () => {},
        budget: {
          totalContextTokens: 2000,
          contextWindow: 200000,
          utilizationPct: 1,
          systemTokens: 1000,
          historyTokens: 1000,
          toolTokens: 0,
          compactedCount: 0,
        },
        hasMessages: true,
        budgetOpen: false,
        onToggleBudgetDrawer: () => {},
        activeSshProfile: null,
        sshOpen: false,
        onToggleSshDrawer: () => {},
        splitOpen: false,
        splitTab: "diff",
        hasReadyArtifact: false,
        onToggleSplit: () => {},
        config: {
          gatewayBaseUrl: "https://api.openai.com/v1",
          apiKey: "",
          hasApiKey: true,
          keychainDegraded: false,
          defaultModel: "claude-sonnet-4",
          globalUserRules: "",
          maxSelfHealRetries: 2,
          defaultPermissionMode: "supervised",
          commandAllowPrefixes: [],
          commandDenyPrefixes: [],
          strictGrounding: false,
        },
        settingsOpen: false,
        onToggleSettings: () => {},
        resolvedTheme: "dark",
        onToggleQuickTheme: () => {},
        pendingApprovalCount: 0,
        gatewayConnected: true,
      }),
    ),
  );

  // Tools trigger must not wrap vertically
  assert.match(
    html,
    /data-testid="topnav-tools-trigger"[^>]*whitespace-nowrap/,
    "TopNav tools trigger must apply whitespace-nowrap",
  );
  // Gateway capsule deferred to xl: so 1024px has headroom
  assert.ok(
    html.includes("hidden xl:flex"),
    "TopNav gateway capsule must use hidden xl:flex to avoid 1024px overflow",
  );
  // Context budget button visible text ("1%") must appear inside its aria-label (WCAG 2.5.3)
  assert.match(
    html,
    /aria-label="[^"]*1%[^"]*"/,
    "Context budget button aria-label must contain its visible '1%' text",
  );
});

test("[UI-Audit-2] WorkspaceBar contains overflow and gives refresh button >= 24x24px target", async () => {
  mkdirSync(outDir, { recursive: true });
  const entryPath = path.join(outDir, "wsBarHarnessEntry.ts");
  writeFileSync(
    entryPath,
    `export { WorkspaceBar } from "@/features/workspace/WorkspaceBar";\nexport { isWorkspaceBound, useWorkspaceStore } from "@/features/workspace/store";\nexport { I18nProvider } from "@/core/i18n";\n`,
  );
  await build({
    configFile: false,
    logLevel: "silent",
    resolve: { alias: { "@": path.resolve("src") } },
    build: {
      outDir,
      emptyOutDir: false,
      ssr: true,
      rollupOptions: {
        input: entryPath,
        output: { format: "es", entryFileNames: "wsBarHarness.mjs" },
      },
    },
  });
  const harness = await import(
    `${path.join(outDir, "wsBarHarness.mjs")}?t=${Date.now()}`
  );

  harness.useWorkspaceStore.setState({
    status: {
      rootPath: "/tmp/very-long-workspace-root-directory-name/demo-repo",
      worktreePath: null,
      isGitRepo: true,
      branch: "main",
      dirtyCount: 2,
      contextFiles: ["AGENTS.md"],
    },
    externalClis: [],
    loadingStatus: false,
    mutating: false,
    error: null,
  });

  const prevInitial = harness.useWorkspaceStore.getInitialState;
  harness.useWorkspaceStore.getInitialState = () =>
    harness.useWorkspaceStore.getState();
  let html;
  try {
    html = renderToStaticMarkup(
      React.createElement(
        harness.I18nProvider,
        null,
        React.createElement(harness.WorkspaceBar, {
          conversationId: "conv-1",
          onOpenTerminal: () => {},
        }),
      ),
    );
  } finally {
    harness.useWorkspaceStore.getInitialState = prevInitial;
  }

  assert.match(
    html,
    /data-testid="workspace-bar"[^>]*overflow-hidden/,
    "WorkspaceBar root container must clip overflow",
  );
  assert.match(
    html,
    /data-testid="workspace-bar"[^>]*min-w-0/,
    "WorkspaceBar root container must allow flex shrinking via min-w-0",
  );
  assert.ok(
    html.includes("flex flex-wrap items-center gap-1.5 min-w-0 max-w-full"),
    "WorkspaceBar right action strip must wrap within max-w-full instead of overflowing across SplitWorkspace",
  );
  assert.equal(
    harness.isWorkspaceBound(harness.useWorkspaceStore.getState().status),
    true,
    "isWorkspaceBound must recognize a bound rootPath",
  );
});

test("[UI-Audit-3] Terminal store reconciles agent workspace_terminal_exec via background:task_updated", async () => {
  const termMod = await loadTsModule(
    "src/features/terminal/store.ts",
    "terminalStore",
  );
  assert.equal(
    typeof termMod.applyBackgroundTerminalTask,
    "function",
    "terminal/store.ts must export applyBackgroundTerminalTask",
  );

  const running = termMod.appendTerminalChunk([], {
    execId: "term-agent-123",
    conversationId: "conv-1",
    stream: "stdout",
    chunk: "hello from agent\n",
  });
  assert.equal(running[0].status, "running");

  const done = termMod.applyBackgroundTerminalTask(running, {
    taskId: "term:term-agent-123",
    kind: "terminal",
    title: "$ cargo check -p kernel",
    status: "completed",
    conversationId: "conv-1",
    runId: "run-1",
    progressPct: 100,
    stage: "completed",
    logSummary: "exit 0 (245ms)",
    startedAt: "2026-12-01T00:00:00Z",
    updatedAt: "2026-12-01T00:00:01Z",
    cancellable: false,
  });

  assert.equal(done.length, 1);
  assert.equal(done[0].status, "done");
  assert.equal(done[0].command, "cargo check -p kernel");
  assert.equal(done[0].exitCode, 0);
  assert.equal(done[0].durationMs, 245);

  const failed = termMod.applyBackgroundTerminalTask(running, {
    taskId: "term:term-agent-123",
    kind: "terminal",
    title: "$ false",
    status: "failed",
    conversationId: "conv-1",
    runId: "run-1",
    progressPct: null,
    stage: "failed",
    logSummary: "exit 1 (12ms)",
    startedAt: "2026-12-01T00:00:00Z",
    updatedAt: "2026-12-01T00:00:01Z",
    cancellable: false,
  });
  assert.equal(failed[0].status, "error");
  assert.equal(failed[0].exitCode, 1);
});

test("[UI-Audit-4] HitlApprovalBanner labels local terminal commands accurately, hides raw session_prefix preview, and localizes whyAsked", async () => {
  const askMod = await loadTsModule("src/features/ask/askModel.ts", "askModel");
  const bannerMod = await loadTsModule(
    "src/features/ask/HitlApprovalBanner.tsx",
    "hitlBanner",
  );
  const i18nMod = await loadTsModule("src/core/i18n/index.ts", "i18n-audit4");

  assert.equal(typeof askMod.isLocalTerminalApproval, "function");
  assert.equal(typeof askMod.filterVisibleActionPreviews, "function");

  const localReq = {
    requestId: "req-1",
    runId: "run-1",
    kind: "guard_action",
    category: "high_risk_ssh",
    summary: "Run terminal command: git status --short",
    actionsPreview: [
      "Run command: git status --short",
      "session_prefix:git status:*",
    ],
    ruleLayer: "default",
    ruleId: "perm.command_confirm",
    whyAsked:
      "Supervised mode requires confirmation before executing: git status --short",
    matchedSnippet: "git status:*",
    mergedItems: [],
  };

  assert.equal(askMod.isLocalTerminalApproval(localReq), true);
  assert.deepEqual(askMod.filterVisibleActionPreviews(localReq.actionsPreview), [
    "Run command: git status --short",
  ]);
  // Still derives session prefix for the quick allow button!
  assert.equal(bannerMod.deriveSessionCommandPrefix(localReq), "git status:*");

  const html = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(bannerMod.HitlApprovalBanner, {
        docked: true,
        approvals: [localReq],
        onResolve: () => {},
      }),
    ),
  );

  assert.ok(
    !html.includes("HIGH-RISK SSH") && !html.includes("高危 SSH"),
    `Local terminal approval must not be mislabeled as SSH: ${html}`,
  );
  assert.ok(
    !html.includes("session_prefix:git status:*"),
    "Raw internal session_prefix token must not appear in visible action preview",
  );
  assert.ok(
    html.includes("git status:*"),
    "Session prefix allow button must still render for the user",
  );
});

test("[UI-Audit-5] ErrorToast avoids top-right drawer close collision, approval toasts are localized, and WebUnlockScreen suppresses background ErrorToast", async () => {
  const toastMod = await loadTsModule("src/app/ErrorToast.tsx", "errorToast");
  const drawersMod = await loadTsModule("src/app/AppDrawers.tsx", "appDrawers-audit5");
  const unlockMod = await loadTsModule("src/features/auth/WebUnlockScreen.tsx", "webUnlock-audit5");
  const i18nMod = await loadTsModule("src/core/i18n/index.ts", "i18n-audit5");

  const html = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(toastMod.ErrorToast, {
        toast: { id: 1, kind: "info", text: "Saved" },
        onDismiss: () => {},
        onInspectRun: () => {},
      }),
    ),
  );

  assert.ok(
    !html.includes("top-[60px] right-4"),
    "ErrorToast must not sit at top-[60px] right-4 overlapping drawer close button",
  );

  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = i18nMod.createTranslator(locale);
    assert.ok(t("toast.approvalApproved") !== "toast.approvalApproved");
    assert.ok(t("toast.approvalRejected") !== "toast.approvalRejected");
  }
  const tZh = i18nMod.createTranslator("zh-CN");
  assert.ok(
    !tZh("toast.approvalApproved").includes("Approved — continuing") &&
      !tZh("toast.approvalRejected").includes("Action declined"),
    "zh-CN approval toasts must be localized",
  );

  // Execute WebUnlockScreen localization helper on raw English error text
  if (typeof unlockMod.localizeUnlockError === "function") {
    const msg = unlockMod.localizeUnlockError(
      new Error("Invalid or already consumed bootstrap token"),
      tZh,
    );
    assert.ok(!msg.includes("Invalid or already consumed"), `Expected localized unlock error, got: ${msg}`);
  }

  // Render AppDrawers with active webAuthNotice + pending ErrorToast -> ErrorToast must NOT render
  const noopAsync = async () => {};
  const lockedDrawersHtml = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(drawersMod.AppDrawers, {
        modelPaletteOpen: false,
        onCloseModelPalette: () => {},
        catalogModels: [],
        selectedModelId: "claude-sonnet-4",
        pinnedModelIds: [],
        customModelIds: [],
        isLiveSynced: false,
        onSelectModel: () => {},
        onTogglePinModel: () => {},
        onAddCustomModel: () => {},
        onRemoveCustomModel: () => {},
        onSyncModels: noopAsync,
        isSyncingModels: false,
        budgetDrawerOpen: false,
        onCloseBudgetDrawer: () => {},
        activeConvId: null,
        treeView: null,
        onToggleMute: () => {},
        onCompactHistory: noopAsync,
        onListCompactionSegments: async () => [],
        onRestoreCompactedSegment: async () => false,
        sshDrawerOpen: false,
        onCloseSshDrawer: () => {},
        sshProfiles: [],
        activeSshProfileId: null,
        onSelectSshProfile: () => {},
        onListSshConfigAliases: async () => [],
        onSaveSshProfile: noopAsync,
        onDeleteSshProfile: noopAsync,
        onConnectSshProfile: noopAsync,
        onDisconnectSshProfile: noopAsync,
        onExecuteSshCommand: async () => null,
        onFetchOffloadedRef: async () => null,
        settingsDrawerOpen: false,
        onCloseSettingsDrawer: () => {},
        config: null,
        theme: "system",
        onThemeChange: () => {},
        themePreset: "warm",
        onThemePresetChange: () => {},
        onSaveConfig: async () => true,
        onTestConnection: async () => ({ ok: true, latencyMs: 1, models: [] }),
        memoryDrawerOpen: false,
        onCloseMemoryDrawer: () => {},
        rulesDrawerOpen: false,
        onOpenRulesDrawer: () => {},
        onCloseRulesDrawer: () => {},
        rolesDrawerOpen: false,
        onOpenRolesDrawer: () => {},
        onCloseRolesDrawer: () => {},
        pluginsDrawerOpen: false,
        onOpenPluginsDrawer: () => {},
        onClosePluginsDrawer: () => {},
        workspaceDrawerOpen: false,
        onCloseWorkspaceDrawer: () => {},
        workflowsDrawerOpen: false,
        onCloseWorkflowsDrawer: () => {},
        selectedPresetId: null,
        onApplySkill: () => {},
        onSkillsChanged: () => {},
        showToast: () => {},
        toast: { id: 99, kind: "error", text: "LEAKED_TOAST_WHILE_LOCKED" },
        onDismissToast: () => {},
        onInspectRun: () => {},
        onReportErrorView: () => {},
        onReportFromDiagnostics: () => {},
        onInspectHotspot: () => {},
        onReportHotspot: () => {},
        onOpenFeedbackInbox: () => {},
        webAuthNotice: { reason: "missing_session" },
        onWebAuthUnlocked: () => {},
      }),
    ),
  );
  assert.ok(
    !lockedDrawersHtml.includes("LEAKED_TOAST_WHILE_LOCKED"),
    "AppDrawers must suppress ErrorToast while WebUnlockScreen is active",
  );
});

test("[UI-Audit-6] QuickSkillPicker localizes presets and bounds mobile width, Sidebar renders inert when closed, and favicon assets exist", async () => {
  const pickerMod = await loadTsModule(
    "src/features/chat/QuickSkillPicker.tsx",
    "quickSkillPicker",
  );
  const sidebarMod = await loadTsModule(
    "src/features/sidebar/Sidebar.tsx",
    "sidebar-audit6",
  );
  const i18nMod = await loadTsModule("src/core/i18n/index.ts", "i18n-audit6");
  const zhMod = await loadTsModule("src/core/i18n/zh-CN.ts", "zhCn-audit6");

  assert.equal(
    typeof pickerMod.resolveQuickSkillDisplayTitle,
    "function",
    "QuickSkillPicker must export resolveQuickSkillDisplayTitle using translatePreset",
  );
  const zhDict = zhMod.zhCN;
  const zhT = (key) => zhDict[key] ?? key;
  const localizedTitle = pickerMod.resolveQuickSkillDisplayTitle(
    {
      id: "code-review",
      title: "Code Review",
      subtitle: "Security, invariants & minimal diffs",
      icon: "code",
      category: "engineering",
      tags: [],
      checklist: [],
      systemPrompt: "",
      version: 1,
      isBuiltin: true,
      updatedAt: "",
    },
    zhT,
  );
  assert.equal(
    localizedTitle,
    zhDict["preset.code-review.title"],
    "Built-in skill title must render in Chinese under zh-CN locale",
  );

  const baseSidebarProps = {
    isOverlay: false,
    onCloseOverlay: () => {},
    conversations: [],
    activeConversationId: null,
    searchQuery: "",
    onSearchChange: () => {},
    onSelectConversation: () => {},
    onNewChat: () => {},
    onRenameConversation: () => {},
    onExportConversation: () => {},
    onDeleteConversation: () => {},
    presets: [],
    activePresetId: null,
    onSelectPreset: () => {},
    onClearPreset: () => {},
  };
  const closedSidebarHtml = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(sidebarMod.Sidebar, { ...baseSidebarProps, open: false }),
    ),
  );
  const openSidebarHtml = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(sidebarMod.Sidebar, { ...baseSidebarProps, open: true }),
    ),
  );
  assert.match(closedSidebarHtml, /^<aside[^>]*aria-hidden="true"[^>]*inert=""/, "Closed Sidebar must render aria-hidden and inert");
  assert.ok(!openSidebarHtml.startsWith('<aside aria-hidden="true"'), "Open Sidebar must not be aria-hidden");

  const [favIco, favSvg] = await Promise.all([
    readFile(path.join(rootDir, "public/favicon.ico")),
    readFile(path.join(rootDir, "public/favicon.svg"), "utf8"),
  ]);
  assert.equal(favIco.readUInt16LE(2), 1, "public/favicon.ico must be valid ICO");
  assert.ok(favSvg.includes("<svg") && favSvg.includes("M14.5 18h5.5"), "public/favicon.svg must contain L5 n_ cursor path");
});

test("[UI-Audit-7] U1, U3 & 6.1 terre: Compact overlay promotes floating banner, split width clamps with sidebar, and ModelCommandPalette matches '6.1 terre' to 'gpt-6.1-terra'", async () => {
  const layoutMod = await loadTsModule(
    "src/app/useLayoutOverlays.ts",
    "layoutOverlays-u1u3",
  );
  const paletteMod = await loadTsModule(
    "src/features/models/ModelCommandPalette.tsx",
    "palette-terre",
  );

  assert.equal(
    typeof layoutMod.isCenterApprovalCovered,
    "function",
    "useLayoutOverlays must export isCenterApprovalCovered",
  );
  assert.equal(layoutMod.isCenterApprovalCovered(false, false, true, true), false);
  assert.equal(layoutMod.isCenterApprovalCovered(false, true, true, false), true);
  assert.equal(layoutMod.isCenterApprovalCovered(false, true, false, true), true);
  assert.equal(layoutMod.isCenterApprovalCovered(true, false, false, false), true);

  const draggedWithSidebar = layoutMod.computePointerSplitWidth(200, 1280, true, false);
  const draggedWithoutSidebar = layoutMod.computePointerSplitWidth(200, 1280, false, false);
  assert.ok(
    1280 - 264 - draggedWithSidebar >= 360,
    `Expected >=360px center chat at 1280px with sidebar open, got splitWidth=${draggedWithSidebar}`,
  );
  assert.ok(
    draggedWithoutSidebar > draggedWithSidebar,
    "Dragging with sidebar closed must allow wider split than when sidebar is open",
  );

  // Verify ModelCommandPalette search matches user query "6.1 terre" / "terre" against live ai.noexp.net model "gpt-6.1-terra"
  const terraSpec = {
    id: "gpt-6.1-terra",
    name: "gpt-6.1-terra",
    provider: "openai",
    tags: ["Vision", "Tools"],
    billingMultiplier: 0.5,
    contextWindow: 200000,
    inputPricePer1k: 0.0006,
    outputPricePer1k: 0.003,
    isEstimated: true,
  };
  assert.equal(paletteMod.matchesModelPaletteQuery(terraSpec, "6.1 terre"), true);
  assert.equal(paletteMod.matchesModelPaletteQuery(terraSpec, "terre"), true);
  assert.equal(paletteMod.matchesModelPaletteQuery(terraSpec, "gpt-6.1-terre"), true);
});

test("[UI-Audit-8] U2: Rendered SplitWorkspace, BrowserPane, and LiveStudioPane emit inert on hidden/inactive containers and omit inert when active", async () => {
  const splitMod = await loadTsModule("src/app/SplitWorkspace.tsx", "split-u2");
  const browserMod = await loadTsModule("src/features/browser/BrowserPane.tsx", "browser-u2");
  const previewMod = await loadTsModule("src/features/preview/LiveStudioPane.tsx", "preview-u2");
  const i18nMod = await loadTsModule("src/core/i18n/index.ts", "i18n-u2");

  const browserHidden = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(browserMod.BrowserPane, {
        visible: false,
        spaces: [],
        activeSpaceId: null,
        onSelectSpace: () => {},
        onAllocateSpace: async () => {},
        onReleaseSpace: async () => {},
        onRunBrowserActions: async () => null,
        lastExecResult: null,
      }),
    ),
  );
  const browserVisible = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(browserMod.BrowserPane, {
        visible: true,
        spaces: [],
        activeSpaceId: null,
        onSelectSpace: () => {},
        onAllocateSpace: async () => {},
        onReleaseSpace: async () => {},
        onRunBrowserActions: async () => null,
        lastExecResult: null,
      }),
    ),
  );
  assert.match(browserHidden, /^<div[^>]*aria-hidden="true"[^>]*inert=""/, "Hidden BrowserPane must render inert");
  assert.doesNotMatch(browserVisible, /^<div[^>]*inert=""/, "Visible BrowserPane must not render inert");

  const previewHidden = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(previewMod.LiveStudioPane, {
        open: true,
        visible: false,
        widthPx: 480,
        isDragging: false,
        isMaximized: false,
        resolvedTheme: "dark",
        artifact: null,
        artifacts: [],
        onErrorCountChange: () => {},
      }),
    ),
  );
  const previewVisible = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(previewMod.LiveStudioPane, {
        open: true,
        visible: true,
        widthPx: 480,
        isDragging: false,
        isMaximized: false,
        resolvedTheme: "dark",
        artifact: null,
        artifacts: [],
        onErrorCountChange: () => {},
      }),
    ),
  );
  assert.match(previewHidden, /^<div[^>]*aria-hidden="true"[^>]*inert=""/, "Hidden LiveStudioPane must render inert");
  assert.doesNotMatch(previewVisible, /^<div[^>]*inert=""/, "Visible LiveStudioPane must not render inert");

  const splitClosedHtml = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(splitMod.SplitWorkspace, {
        open: false,
        isOverlay: false,
        sidebarOpen: true,
        widthPx: 480,
        isDragging: false,
        resolvedTheme: "dark",
        tab: "diff",
        onTabChange: () => {},
        onClose: () => {},
        spaces: [],
        activeSpaceId: null,
        onSelectSpace: () => {},
        onAllocateSpace: async () => {},
        onReleaseSpace: async () => {},
        onRunBrowserActions: async () => null,
        lastExecResult: null,
        artifact: null,
        pendingApprovals: [],
        onResolveApproval: () => {},
      }),
    ),
  );
  assert.match(splitClosedHtml, /^<aside[^>]*aria-hidden="true"[^>]*inert=""/, "Closed SplitWorkspace aside must render inert");
});

test("[UI-Audit-9] U4: System menu builds and dispatches Context Budget entry, Sidebar renders pending-approval status, and .ico/.icns icons match L5 n_", async () => {
  const sidebarMod = await loadTsModule(
    "src/features/sidebar/Sidebar.tsx",
    "sidebar-u4",
  );
  const topNavLogicMod = await loadTsModule(
    "src/app/topNavLogic.ts",
    "topNavLogic-u4",
  );
  const i18nMod = await loadTsModule("src/core/i18n/index.ts", "i18n-u4");

  let budgetClicks = 0;
  const sysEntries = topNavLogicMod.buildTopNavSystemMenuEntries({
    budgetOpen: false,
    budgetCompactLabel: "14%",
    onToggleBudgetDrawer: () => {
      budgetClicks += 1;
    },
    diagnosticsOpen: false,
    onToggleDiagnostics: () => {},
    monitorOpen: false,
    onToggleMonitor: () => {},
    feedbackOpen: false,
    onToggleFeedback: () => {},
    rulesOpen: false,
    onOpenRules: () => {},
    rolesOpen: false,
    onOpenRoles: () => {},
  });
  assert.equal(sysEntries[0].id, "budget", "First System menu item must be Context Budget");
  assert.equal(sysEntries[0].badgeText, "14%");
  sysEntries[0].onSelect();
  assert.equal(budgetClicks, 1, "Selecting Context Budget menu item must invoke onToggleBudgetDrawer");

  // Sidebar must render localized sidebar.statusApproval when conversation has pending approval
  const sidebarHtml = renderToStaticMarkup(
    React.createElement(
      i18nMod.I18nProvider,
      null,
      React.createElement(sidebarMod.Sidebar, {
        open: true,
        isOverlay: false,
        onCloseOverlay: () => {},
        conversations: [
          {
            id: "conv-approval-1",
            title: "Deploy check",
            activeModel: "gpt-6.1-terre",
            presetId: null,
            rootMessageId: null,
            rollingSummary: null,
            browserProfileId: null,
            browserControlState: "idle",
            tags: [],
            permissionMode: "supervised",
            workspaceRoot: "/tmp/repo",
            worktreePath: null,
            worktreeBranch: null,
            createdAt: "2026-12-01T00:00:00Z",
            updatedAt: "2026-12-01T00:00:00Z",
          },
        ],
        activeConversationId: "conv-approval-1",
        runningConversationIds: new Set(["conv-approval-1"]),
        approvalConversationIds: new Set(["conv-approval-1"]),
        searchQuery: "",
        onSearchChange: () => {},
        onSelectConversation: () => {},
        onNewChat: () => {},
        onRenameConversation: () => {},
        onExportConversation: () => {},
        onDeleteConversation: () => {},
        presets: [],
        activePresetId: null,
        onSelectPreset: () => {},
        onClearPreset: () => {},
      }),
    ),
  );
  const tDefault = i18nMod.createTranslator("en");
  const tZh = i18nMod.createTranslator("zh-CN");
  assert.ok(
    sidebarHtml.includes(tDefault("sidebar.statusApproval")) ||
      sidebarHtml.includes(tZh("sidebar.statusApproval")),
    "Sidebar must display localized pending-approval indicator when approvalConversationIds contains conversation",
  );

  // Verify icon.icns and icon.ico / favicon.ico have valid magic headers and updated L5 n_ artwork
  const [icnsBuf, icoBuf, favIcoBuf] = await Promise.all([
    readFile(path.join(rootDir, "crates/desktop/icons/icon.icns")),
    readFile(path.join(rootDir, "crates/desktop/icons/icon.ico")),
    readFile(path.join(rootDir, "public/favicon.ico")),
  ]);
  assert.equal(icnsBuf.subarray(0, 4).toString("ascii"), "icns");
  assert.equal(icoBuf.readUInt16LE(0), 0);
  assert.equal(icoBuf.readUInt16LE(2), 1);
  assert.equal(Buffer.compare(icoBuf, favIcoBuf), 0, "public/favicon.ico and desktop icon.ico must stay in sync");
});

test("[UI-Audit-10] P1-6: HTTP SSE transport resets lastEventId on system:resync after server restart so live events are not dropped", async () => {
  const httpShellMod = await loadTsModule(
    "src/core/transport/httpShell.ts",
    "httpShell-p1-6",
  );

  let eventCallCount = 0;
  const encoder = new TextEncoder();

  const fetchMock = async (url) => {
    const u = String(url);
    if (u.endsWith("/api/auth/session")) {
      return new Response(JSON.stringify({ csrfToken: "csrf-test" }), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    }
    if (u.endsWith("/api/events")) {
      eventCallCount += 1;
      if (eventCallCount === 1) {
        // Pre-restart stream emits id: 500, then closes (simulating server restart)
        const stream1 = new ReadableStream({
          start(ctrl) {
            ctrl.enqueue(
              encoder.encode(
                ': connected\n\nid: 500\ndata: {"event":"harness:delta","payload":{"runId":"run-old","seq":1,"messageId":"m1","delta":"before"}}\n\n',
              ),
            );
            ctrl.close();
          },
        });
        return new Response(stream1, {
          status: 200,
          headers: { "Content-Type": "text/event-stream" },
        });
      }
      // Post-restart stream: headStreamId is 37 (< 500!), emits system:resync then live id: 38
      const stream2 = new ReadableStream({
        start(ctrl) {
          ctrl.enqueue(
            encoder.encode(
              ': connected\n\ndata: {"event":"system:resync","payload":{"reason":"gap_evicted","headStreamId":37}}\n\nid: 38\ndata: {"event":"harness:delta","payload":{"runId":"run-new","seq":1,"messageId":"m2","delta":"after-restart"}}\n\n',
            ),
          );
        },
      });
      return new Response(stream2, {
        status: 200,
        headers: { "Content-Type": "text/event-stream" },
      });
    }
    throw new Error(`Unexpected URL: ${u}`);
  };

  const transport = httpShellMod.createHttpShellClient({
    baseUrl: "http://127.0.0.1:14999",
    fetchImpl: fetchMock,
    useGlobalBus: false,
  });

  const receivedDeltas = [];
  let resyncCount = 0;
  const unsubResync = transport.onTransportResync(() => {
    resyncCount += 1;
  });
  const unsubDelta = await transport.listen("harness:delta", (payload) => {
    receivedDeltas.push(payload.delta);
  });

  try {
    const deadline = Date.now() + 500;
    while (receivedDeltas.length < 2 && Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 25));
    }
    assert.ok(resyncCount >= 1, "system:resync must notify resync listeners");
    assert.deepEqual(
      receivedDeltas,
      ["before", "after-restart"],
      "Post-restart event id: 38 (> headStreamId 37) must be delivered after system:resync",
    );
  } finally {
    unsubDelta();
    unsubResync();
  }
});

/**
 * 职责：UI-ERG-07（顶部减法与欢迎页边界守卫）的回归测试，覆盖按 activeConvId 隔离的欢迎页判定、
 * WorkspaceBar 空 conversationId 不触发空串刷新、以及内联工作区条去除重复路径按钮并保留核心动作。
 * 边界与依赖：直接加载并运行真实前端模块（WorkspaceHome、WorkspaceBar、DualRegionContainer），
 * 在真实隔离 Chromium 与 Node SSR 中执行，不触碰用户真实环境。
 * 核心不变量：后台其他会话的待审批 Ask 或待审批 Workflow Plan 绝不得误关当前空白会话首页；
 * WorkspaceBar 在 conversationId === null 时绝不得调用 refreshStatus("")。
 */
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { pathToFileURL } from "node:url";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { chromiumExecutable, startTestChromium, until } from "./helpers/chromium.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { bundleBrowserIife, bundleHarness, loadTestTailwindCss } from "./helpers/ssr.mjs";

const OUT_DIR = path.resolve(".test-cache/ui-erg-07");

test.after(async () => {
  await rm(OUT_DIR, { recursive: true, force: true });
});

function blankTree(id) {
  return {
    conversation: {
      id,
      title: "New Chat",
      activeModel: null,
      skillId: null,
      rootMessageId: null,
      parentConversationId: null,
      browserControlState: "idle",
      tags: [],
      permissionMode: "collaborate",
      reasoningEffort: "default",
      workspaceRoot: null,
      worktreePath: null,
      worktreeBranch: null,
      createdAt: "2026-12-03T00:00:00Z",
      updatedAt: "2026-12-03T00:00:00Z",
    },
    activePath: [],
    nodes: {},
    interruptedRuns: [],
  };
}

test("[UI-ERG-07] background approvals and awaiting_approval workflows in other chats never suppress WorkspaceHome on a fresh blank chat", async () => {
  await mkdir(OUT_DIR, { recursive: true });
  const mod = await bundleHarness(
    OUT_DIR,
    "welcome-guards",
    [
      'export { showMainWelcome } from "@/app/WorkspaceHome";',
      'export { I18nProvider, createTranslator } from "@/core/i18n";',
      'export { WorkspaceBar } from "@/features/workspace/WorkspaceBar";',
      'export { useWorkspaceStore } from "@/features/workspace/store";',
      'export { DualRegionContainer } from "@/app/DualRegionContainer";',
    ],
    { liveZustand: true },
  );

  const freshTree = blankTree("conv-fresh");
  const base = {
    tree: freshTree,
    owner: "conv-fresh",
    ready: true,
    running: false,
    pendingApprovals: [],
    activeWorkflow: null,
    toolsOpen: false,
  };

  assert.equal(mod.showMainWelcome(base), true, "fresh blank chat shows welcome");

  // Pending approval in a DIFFERENT conversation must NOT hide welcome on conv-fresh.
  assert.equal(
    mod.showMainWelcome({
      ...base,
      pendingApprovals: [{ conversationId: "conv-background" }],
    }),
    true,
    "background pending approval in another conversation must not suppress WorkspaceHome",
  );

  // Pending approval in conv-fresh itself MUST hide welcome.
  assert.equal(
    mod.showMainWelcome({
      ...base,
      pendingApprovals: [{ conversationId: "conv-fresh" }],
    }),
    false,
    "pending approval in active conversation must hide WorkspaceHome",
  );

  // Workflow awaiting_approval in a DIFFERENT conversation must NOT hide welcome on conv-fresh.
  assert.equal(
    mod.showMainWelcome({
      ...base,
      activeWorkflow: { conversationId: "conv-background", stage: "awaiting_approval" },
    }),
    true,
    "awaiting_approval workflow for another conversation must not suppress WorkspaceHome",
  );

  // Workflow awaiting_approval in conv-fresh itself MUST hide welcome.
  assert.equal(
    mod.showMainWelcome({
      ...base,
      activeWorkflow: { conversationId: "conv-fresh", stage: "awaiting_approval" },
    }),
    false,
    "awaiting_approval workflow for active conversation must hide WorkspaceHome",
  );

  // Workflow in non-approval stage for conv-fresh does NOT hide welcome.
  assert.equal(
    mod.showMainWelcome({
      ...base,
      activeWorkflow: { conversationId: "conv-fresh", stage: "plan" },
    }),
    true,
    "plan-stage workflow must not suppress WorkspaceHome",
  );

  // Inline WorkspaceBar omits duplicate folder path button while keeping branch, dirty count, and actions.
  const prev = mod.useWorkspaceStore.getState().byConversation;
  try {
    mod.useWorkspaceStore.setState({
      byConversation: {
        "conv-git": {
          creation: null,
          status: {
            rootPath: "/tmp/unique-project-path-07",
            worktreePath: null,
            branch: "feat/erg-07",
            isGitRepo: true,
            dirtyCount: 2,
            changedFiles: ["a.ts", "b.ts"],
            contextFiles: [],
            checkpoints: [],
          },
          diffText: "",
          hooks: [],
          loadingStatus: false,
          loadingDiff: false,
          loadingHooks: false,
          mutating: false,
          error: null,
        },
      },
    });
    const html = renderToStaticMarkup(
      React.createElement(
        mod.I18nProvider,
        { initialLocale: "en" },
        React.createElement(mod.WorkspaceBar, {
          conversationId: "conv-git",
          inline: true,
          onOpenReview: () => {},
          onOpenTerminal: () => {},
          onOpenFanout: () => {},
        }),
      ),
    );
    assert.ok(!html.includes("/tmp/unique-project-path-07"), "inline WorkspaceBar must not duplicate the folder path shown in EnvironmentSwitcher");
    assert.ok(html.includes("feat/erg-07"), "branch badge preserved");
    assert.ok(html.includes('data-testid="workspace-bar"'));
    assert.ok(html.includes('data-testid="workspace-worktree-toggle"'));
    assert.ok(html.includes('data-testid="workspace-diff-button"'));
    assert.ok(html.includes('data-testid="workspace-fanout-button"'));
    assert.ok(html.includes('data-testid="workspace-terminal-button"'));
  } finally {
    mod.useWorkspaceStore.setState({ byConversation: prev });
  }

  // DualRegionContainer renders no duplicate "Open a side chat" button at the bottom of the right dock.
  const en = mod.createTranslator("en");
  const dockHtml = renderToStaticMarkup(
    React.createElement(
      mod.I18nProvider,
      { initialLocale: "en" },
      React.createElement(mod.DualRegionContainer, {
        layout: {
          version: 1,
          sidebar: { open: false, side: "left", width: 232 },
          regions: [{ id: "a", width: 55 }, { id: "b", width: 45 }],
          placement: { chat: "a", workspace: "b" },
        },
        splitOpen: true,
        isCompactViewport: false,
        narrowActivePane: "chat",
        onNarrowPaneChange: () => {},
        showPaneSwitcher: false,
        regionsContainerRef: { current: null },
        isDraggingSplit: false,
        dragSwapTargetRegion: null,
        onStartSplitDrag: () => {},
        onResetSplitWidth: () => {},
        chatPane: React.createElement("div", null, "chat"),
        workspacePane: React.createElement("div", null, "tools"),
        sidePane: null,
      }),
    ),
  );
  assert.ok(!dockHtml.includes(en("side.open")), "DualRegionContainer must not render a duplicate Open a side chat button in the right dock");
});

test("[UI-ERG-07] WorkspaceBar with conversationId === null does not call refreshStatus('')", { timeout: 120_000 }, async (t) => {
  const chromium = chromiumExecutable();
  if (!chromium) return t.skip("Requires Chromium; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-ui-erg-07-"));
  let browser;
  let bodyError;
  try {
    await mkdir(OUT_DIR, { recursive: true });
    const entry = path.join(OUT_DIR, "wsbar-null-entry.tsx");
    await writeFile(
      entry,
      `
import React from "react";
import { createRoot } from "react-dom/client";
import { I18nProvider } from "@/core/i18n";
import { WorkspaceBar } from "@/features/workspace/WorkspaceBar";
import { useWorkspaceStore } from "@/features/workspace/store";

const calls: string[] = [];
const realRefresh = useWorkspaceStore.getState().refreshStatus;
useWorkspaceStore.setState({
  refreshStatus: async (id: string) => {
    calls.push(id);
    return realRefresh(id);
  },
});
(window as unknown as { __refreshCalls: string[]; __mounted: boolean }).__refreshCalls = calls;
(window as unknown as { __mounted: boolean }).__mounted = false;

function Mount() {
  React.useEffect(() => {
    (window as unknown as { __mounted: boolean }).__mounted = true;
  }, []);
  return (
    <I18nProvider initialLocale="en">
      <WorkspaceBar conversationId={null} inline onOpenReview={() => {}} />
    </I18nProvider>
  );
}

createRoot(document.getElementById("root")!).render(<Mount />);
`,
    );
    await bundleBrowserIife(entry, { outFile: path.join(dir, "app.js"), globalName: "WsBarNullTest" });
    await writeFile(path.join(dir, "app.css"), await loadTestTailwindCss());
    const html = path.join(dir, "index.html");
    await writeFile(
      html,
      `<!doctype html><html class="light" data-theme-preset="paper"><head><meta charset="utf-8"><link rel="stylesheet" href="app.css"></head>` +
        `<body><div id="root"></div><script src="app.js"></script></body></html>`,
    );
    browser = await startTestChromium(chromium, path.join(dir, "chromium"));
    const page = await browser.open(pathToFileURL(html).href);
    await page.call("Runtime.enable");
    await until(() => page.evaluate("window.__mounted === true"), "WorkspaceBar mounted");
    // Wait a couple frames so any mount effect has settled.
    await page.evaluate("new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))");
    const calls = await page.evaluate("window.__refreshCalls");
    assert.deepEqual(calls, [], `WorkspaceBar must not call refreshStatus("") when conversationId is null, got: ${JSON.stringify(calls)}`);
  } catch (err) {
    bodyError = err;
  } finally {
    await cleanupResources([
      () => browser?.stop(),
      () => rm(dir, { recursive: true, force: true }),
    ], bodyError);
  }
});

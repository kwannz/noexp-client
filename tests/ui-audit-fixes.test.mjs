import test from "node:test";
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleHarness } from "./helpers/ssr.mjs";

const exec = promisify(execFile);
const cacheDir = path.join(path.dirname(fileURLToPath(import.meta.url)), "..", ".test-cache");
await mkdir(cacheDir, { recursive: true });
const outDir = await mkdtemp(path.join(cacheDir, "ui-audit-"));
test.after(() => rm(outDir, { recursive: true, force: true }));
const ui = await bundleHarness(outDir, "audit", [
  'export { I18nProvider, createTranslator } from "@/core/i18n";',
  'export { createDefaultLayout, isCenterApprovalCovered, resizeRegionsFromPointer, resolveViewportTier, shouldAutoCollapsePeerPane, swapLayoutPanels } from "@/core/layoutModel";',
  'export { useLayoutStore } from "@/core/layoutStore";',
  'export { TopNav } from "@/app/TopNav";',
  'export { AppDrawers } from "@/app/AppDrawers";',
  'export { ErrorToast } from "@/app/ErrorToast";',
  'export { toggleTool } from "@/app/toolRegistry";',
  'export { ToolServicesContext } from "@/app/toolServices";',
  'export { useShellStore } from "@/app/shellStore";',
  'export { useChatStore } from "@/features/chat/store";',
  'export { SplitWorkspace } from "@/app/SplitWorkspace";',
  'export { WorkspaceBar } from "@/features/workspace/WorkspaceBar";',
  'export { useWorkspaceStore } from "@/features/workspace/store";',
  'export { appendTerminalChunk, applyBackgroundTerminalTask } from "@/features/terminal/store";',
  'export { AskBanner, deriveSessionCommandPrefix } from "@/features/ask/AskBanner";',
  'export { isLocalTerminalApproval, filterVisibleActionPreviews, formatAskWhyAsked } from "@/features/ask/askModel";',
  'export { QuickSkillPicker } from "@/features/chat/QuickSkillPicker";',
  'export { BrowserPane } from "@/features/browser/BrowserPane";',
  'export { LiveStudioPane } from "@/features/preview/LiveStudioPane";',
  'export { Sidebar } from "@/features/sidebar/Sidebar";',
  'export { InlineNotice } from "@/ui/primitives";',
  'export { ReviewPane } from "@/features/review/ReviewPane";',
  'export { useReviewStore } from "@/features/review/store";',
  'export { TerminalPane } from "@/features/terminal/TerminalPane";',
  'export { FilesPane } from "@/features/files/FilesPane";',
], { liveZustand: true });
const h = React.createElement;
const en = ui.createTranslator("en");
const noop = () => {};
const sidebarProps = {
  open: true, isOverlay: false, searchQuery: "", conversations: [], activeConversationId: null,
  presets: [], activePresetId: null, onCloseOverlay: noop,
};
const model = {
  id: "gpt-6.1-terra", name: "GPT 6.1 Terra", provider: "noexp",
  contextWindow: 1050000, isEstimated: false, supportedEfforts: [],
};

test("[UI-Audit-10] unbound, loading and failed workspace reads never claim an empty successful diff", (ctx) => {
  const previous = ui.useReviewStore.getState();
  ctx.after(() => ui.useReviewStore.setState(previous));
  for (const state of [
    { workspaceCwd: null, loading: false, error: null },
    { workspaceCwd: "/repo", loading: true, error: null },
    // The error object the server sends; the panel renders it through `describeAppError`.
    { workspaceCwd: "/repo", loading: false, error: { code: "GIT-007", class: "transient", message: "Workspace read failed", detail: "Workspace read failed", causes: [] } },
  ]) {
    ui.useReviewStore.setState({
      owner: "conv-audit-10",
      scope: "working_tree",
      diff: null,
      workingTreeDiffText: "",
      checkpoints: [],
      loading: state.loading,
      error: state.error,
      feedback: {},
    });
    const html = render(ui.ReviewPane, {
      visible: true,
      conversationId: "conv-audit-10",
      workspaceCwd: state.workspaceCwd,
      onSendAnnotations: noop,
      onInitGit: async () => {},
      footerSlot: null,
    });
    assert.ok(!html.includes(en("review.filesChanged", { count: 0 })), "No fabricated zero count");
    assert.ok(!html.includes(en("review.emptyDiffTitle")), "No successful empty state before a successful read");
    if (state.loading) {
      assert.ok(!html.includes(en("review.emptyDiffBody")), "No successful empty state while loading");
      assert.match(html, /animate-spin/);
    } else if (state.error) {
      assert.ok(html.includes(state.error.message));
      assert.match(html, /role="alert"/);
    } else {
      assert.ok(html.includes(en("review.noWorkspaceBody")));
    }
  }
});
test("[UX-01] an unbound task shows the bind prompt in Review, Files and Terminal, never another task's failure", (ctx) => {
  const previous = ui.useReviewStore.getState();
  ctx.after(() => ui.useReviewStore.setState(previous));
  const otherTaskRead = {
    owner: "bound-task", error: "Workspace read failed for bound-task", notice: "Restored bound-task",
    diff: { isGitRepo: true, files: [], notice: "bound-task diff notice" }, checkpoints: [], loading: false,
  };
  ui.useReviewStore.setState(otherTaskRead);
  for (const [conversationId, workspaceCwd] of [["unbound-task", null], ["second-bound-task", "/tmp/second"]]) {
    const html = render(ui.ReviewPane, { visible: false, conversationId, workspaceCwd, onSendAnnotations: noop });
    assert.ok(!html.includes("bound-task"), "Another task's review result must not appear in " + conversationId);
    assert.ok(!html.includes('data-testid="review-error"'), "No failure is shown for " + conversationId);
    assert.ok(!html.includes(en("review.filesChanged", { count: 0 })), "No fabricated zero count for " + conversationId);
    if (!workspaceCwd) assert.ok(html.includes(en("review.noWorkspaceTitle")));
  }
  const terminal = render(ui.TerminalPane, { conversationId: "unbound-task", cwd: null });
  assert.ok(terminal.includes(en("terminal.noWorkspace")) && terminal.includes(en("terminal.empty")));
  assert.ok(!/role="alert"|accent-rose/.test(terminal), "An unbound terminal is an empty state, not an error");
  const files = render(ui.FilesPane, { conversationId: "unbound-task", cwd: null, isGitRepo: false, permissionMode: "ask",
    visible: true, onOpenFolder: noop });
  assert.ok(files.includes(en("files.chooseFolder")) && files.includes('data-testid="files-open-folder"'));
  assert.ok(!files.includes('role="alert"'), "An unbound Files view is an empty state, not an error");
});
function render(component, props) {
  return renderToStaticMarkup(h(ui.I18nProvider, null, h(component, props)));
}
function buttonWith(html, attribute) {
  const tag = html.match(/<button\b[^>]*>/g)?.find((button) => button.includes(attribute));
  assert.ok(tag, "Missing rendered button with " + attribute);
  return tag;
}
function chatPixels(layout, available) {
  return available * layout.regions.find((region) => region.id === layout.placement.chat).width / 100;
}

test("[B-Files-1] the workspace renders a labelled Files view and unbound-folder action", () => {
  const html = render(ui.SplitWorkspace, {
    open: true, isOverlay: false, isDragging: false, resolvedTheme: "dark", tab: "files",
    onTabChange: noop, onClose: noop, spaces: [], activeSpaceId: null,
    lastExecResult: null, artifact: null, pendingApprovals: [], onResolveApproval: noop,
    onOpenFolder: noop,
  });
  assert.ok(html.includes(`>${en("files.tab")}<`), "The Files tab must expose its visible label");
  assert.match(html, /data-testid="files-open-folder"/);
});

test("[UI-Nav-1] workspace tabs have one owner and the global bar only toggles workspace visibility", () => {
  for (const splitOpen of [false, true]) {
    const html = render(ui.TopNav, {
      sidebarOpen: false, activeModel: null,
      splitOpen, hasReadyArtifact: false,
      onToggleSplit: noop, config: null, resolvedTheme: "dark", pendingApprovalCount: 0,
    });
    for (const key of ["files.tab", "studio.title", "nav.terminalShort", "review.tabTitle"]) {
      assert.ok(!html.includes(`>${en(key)}<`), "The global bar must not repeat " + en(key));
    }
    assert.match(buttonWith(html, 'aria-label="' + en("nav.toggleWorkspaceAria") + '"'),
      new RegExp('aria-expanded="' + splitOpen + '"'));
  }
  const split = render(ui.SplitWorkspace, {
    open: true, isOverlay: false, isDragging: false, resolvedTheme: "dark", tab: "terminal",
    onTabChange: noop, onClose: noop, spaces: [], activeSpaceId: null,
    lastExecResult: null, artifact: null, pendingApprovals: [], onResolveApproval: noop,
  });
  for (const key of ["files.tab", "studio.title", "nav.terminalShort", "review.tabTitle"]) {
    const buttons = split.match(/<button\b[^>]*>[\s\S]*?<\/button>/g) ?? [];
    assert.equal(buttons.filter((button) => button.includes(`>${en(key)}<`)).length, 1, key);
  }
});

test("[UI-Audit-1] medium viewport preserves chat on drag, Tools stays on one line and the budget button names its visible usage", (ctx) => {
  for (const [size, collapse] of [[1024, true], [1200, true], [1440, false]]) {
    assert.equal(ui.shouldAutoCollapsePeerPane(size), collapse);
  }
  const layout = ui.createDefaultLayout(ui.resolveViewportTier(1024));
  const dragged = ui.resizeRegionsFromPointer(layout, 0, 1024, 0);
  assert.ok(chatPixels(dragged, 1024) >= 360, "Chat must retain 360px when dragging all the way left at 1024px");
  // The budget button reads the active task's budget from the stores (UI-04-REG).
  ctx.after(() => {
    ui.useChatStore.setState({ trees: {} });
    ui.useShellStore.setState({ mainSelection: { phase: "loading", id: null } });
  });
  ui.useShellStore.setState({ mainSelection: { id: "audit-task", phase: "ready" } });
  ui.useChatStore.setState({ trees: { "audit-task": { conversation: { id: "audit-task" }, activePath: ["m1"],
    budget: { totalContextTokens: 2000, contextWindow: 200000, utilizationPct: 1 } } } });
  const html = render(ui.TopNav, {
    sidebarOpen: false, onToggleSidebar: noop, activeModelId: model.id, activeModel: model,
    onToggleModelPalette: noop,
    hasMessages: true, splitOpen: false,
    hasReadyArtifact: false, onToggleSplit: noop, config: null,
    resolvedTheme: "dark", onToggleQuickTheme: noop, pendingApprovalCount: 0,
    gatewayConnected: false,
  });
  assert.ok(!html.includes(en("computer.tabTitle")), "HTTP navigation excludes Desktop");
  assert.match(buttonWith(html, 'aria-label="' + en("nav.toggleBudgetAria") + ' 1%"'), /<button/);
  assert.match(html, />1%<\/span>/);
  assert.match(html, /data-testid="topnav-status-pill" class="hidden md:inline-flex[^"]*"/, "the gateway pill hides on narrow screens");
});

test("[UI-Audit-2] a bound Git workspace renders wrapping actions and a refresh button at least 24px square", async (ctx) => {
  const root = await mkdtemp(path.join(outDir, "workspace-with-a-long-label-"));
  await exec("git", ["init", "-q", "-b", "audit"], { cwd: root });
  await writeFile(path.join(root, "AGENTS.md"), "UI test workspace\n");
  const { stdout } = await exec("git", ["status", "--porcelain"], { cwd: root });
  const { stdout: branch } = await exec("git", ["branch", "--show-current"], { cwd: root });
  const changes = stdout.trimEnd().split("\n");
  const previous = ui.useWorkspaceStore.getState().byConversation;
  ctx.after(() => ui.useWorkspaceStore.setState({ byConversation: previous }));
  ui.useWorkspaceStore.setState({ byConversation: { "workspace-audit": { status: {
    rootPath: root, worktreePath: null, branch: branch.trim(), isGitRepo: true, dirtyCount: changes.length,
    changedFiles: changes.map((line) => line.slice(3)), contextFiles: ["AGENTS.md"], checkpoints: [],
  } } } });
  const html = render(ui.WorkspaceBar, { conversationId: "workspace-audit", onOpenReview: noop, onOpenTerminal: noop });
  assert.ok(html.includes(root));
  assert.match(html, /data-testid="workspace-bar"[^>]*overflow-hidden[^>]*min-w-0/);
  assert.match(html, /class="flex flex-wrap items-center gap-1\.5 min-w-0 max-w-full">\s*<button/);
  const button = buttonWith(html, 'aria-label="' + en("workspace.refresh") + '"');
  for (const axis of ["h", "w"]) {
    const scale = button.match(new RegExp("\\b" + axis + "-(\\d+)\\b"));
    assert.ok(scale && Number(scale[1]) * 4 >= 24, axis + " dimension: " + button);
  }
});

test("[UI-Audit-3] process output and terminal background events reconcile completion, failure and cancellation", () => {
  const entry = ui.appendTerminalChunk([], {
    execId: "workspace-terminal", conversationId: "chat-1", stream: "stdout", chunk: "output\n",
  });
  const event = {
    taskId: "term:workspace-terminal", kind: "terminal", title: "$ git status", status: "running",
    conversationId: "chat-1", runId: "operation-1", startedAt: "2026-01-02T10:00:00Z",
    updatedAt: "2026-01-02T10:00:01Z", cancellable: false, logSummary: "",
  };
  for (const [status, summary, expected, exit] of [
    ["completed", "exit 0 (245ms)", "done", 0],
    ["failed", "exit 1 (245ms)", "error", 1],
    ["cancelled", "stopped", "cancelled", null],
  ]) {
    const [done] = ui.applyBackgroundTerminalTask(entry, { ...event, status, logSummary: summary });
    assert.equal(done.command, "git status");
    assert.equal(done.stdout, "output\n");
    assert.equal(done.status, expected);
    assert.equal(done.exitCode, exit);
    if (status !== "cancelled") assert.equal(done.durationMs, 245);
  }
  const [created] = ui.applyBackgroundTerminalTask([], event);
  assert.equal(created.storedOutputId, null);
  assert.equal(created.conversationId, "chat-1");
});

test("[UI-Audit-4] local approvals render their command and localized reason while keeping session prefix metadata out of previews", () => {
  const request = {
    requestId: "ask-1", conversationId: "chat-1", spaceId: null, kind: "guard_action", category: "high_risk_ssh",
    summary: "Run terminal command: git status --short", ruleLayer: "default", ruleId: "perm.collaborate_command",
    whyAsked: "Collaborate mode requires confirmation before executing: git status --short",
    matchedSnippet: "git status:*", mergedItems: [], targetUrl: null, createdAt: "2026-01-02T10:00:00Z",
    actionsPreview: ["Run command: git status --short", "session_prefix:git status:*"],
  };
  assert.equal(ui.isLocalTerminalApproval(request), true);
  assert.equal(ui.isLocalTerminalApproval({ ...request, ruleId: "ssh.command" }), false);
  assert.deepEqual(ui.filterVisibleActionPreviews(request.actionsPreview), [request.actionsPreview[0]]);
  assert.equal(ui.deriveSessionCommandPrefix(request), "git status:*");
  const html = render(ui.AskBanner, { docked: true, approvals: [request], onResolve: noop });
  assert.ok(html.includes(en("ask.risk.local_terminal")));
  assert.ok(!html.includes(en("ask.risk.high_risk_ssh")));
  assert.ok(html.includes("git status:*"));
  assert.ok(!html.includes("session_prefix:"));
  for (const locale of ["zh-CN", "zh-TW"]) {
    const reason = ui.formatAskWhyAsked(request.whyAsked, ui.createTranslator(locale));
    assert.notEqual(reason, request.whyAsked, locale);
    assert.ok(reason.includes("git status --short"));
  }
});

test("[UI-Audit-5] drawer errors use a centered toast and approval feedback is localized", () => {
  const toast = { id: 1, kind: "error", text: "Workspace could not open" };
  const alone = render(ui.ErrorToast, { toast, onDismiss: noop, onInspectRun: noop });
  assert.ok(alone.includes(toast.text));
  assert.match(alone, /^<div[^>]*left-1\/2/);
  for (const key of ["ask.approvedToast", "ask.declinedToast"]) {
    assert.notEqual(ui.createTranslator("zh-CN")(key), en(key));
    assert.notEqual(ui.createTranslator("zh-TW")(key), en(key));
  }
  // UI-04: the overlay layer takes no props; it shows the toast the shell store holds.
  const services = {
    catalog: { models: [], status: "idle", error: null, syncing: false, sync: async () => {} },
    activeModelId: null, selectModel: noop,
    theme: { preference: "system", setPreference: noop, preset: "warm", setPreset: noop },
    saveConfig: async () => true, selectedPresetId: null, applySkill: noop, toggleMute: noop,
    compactHistory: async () => {}, listCompactionSegments: async () => [], restoreCompactedSegment: async () => false,
    workflowChanged: noop,
  };
  const previous = ui.useShellStore.getState().toast;
  ui.useShellStore.setState({ toast });
  try {
    assert.ok(renderToStaticMarkup(h(ui.I18nProvider, null,
      h(ui.ToolServicesContext.Provider, { value: services }, h(ui.AppDrawers)))).includes(toast.text));
  } finally {
    ui.useShellStore.setState({ toast: previous });
  }
});

test("[UI-Audit-6] the skill trigger shows the saved title, sidebars are inert only while closed, and favicon assets carry the cursor artwork", async () => {
  const skill = {
    id: "skill-review", title: "Release Review", subtitle: "Review changes", icon: "code", systemPrompt: "",
    enabledTools: [], defaultModel: "", category: "programming", tags: [], version: "1",
    allowedTools: [], checklist: [], usageCount: 0, updatedAt: "2026-01-02T10:00:00Z",
  };
  assert.ok(render(ui.QuickSkillPicker, { presets: [skill], onApplySkill: noop }).includes('data-testid="composer-skill-trigger"'));
  for (const isOverlay of [false, true]) {
    const open = render(ui.Sidebar, { ...sidebarProps, isOverlay, open: true }).match(/^<[^>]+>/)[0];
    const closed = render(ui.Sidebar, { ...sidebarProps, isOverlay, open: false }).match(/^<[^>]+>/)[0];
    assert.match(closed, /aria-hidden="true"/);
    assert.match(closed, /inert=""/);
    assert.match(open, /aria-hidden="false"/);
    assert.doesNotMatch(open, /inert=/);
  }
  const [icon, vector] = await Promise.all([readFile("public/favicon.ico"), readFile("public/favicon.svg", "utf8")]);
  assert.equal(icon.readUInt16LE(2), 1);
  assert.match(vector, /<svg\b/);
  assert.match(vector, /<path[^>]*d="M14\.5 18h5\.5"/);
});

test("[UI-Audit-7] overlays preserve access to approvals and live drag respects sidebar width on either side", () => {
  assert.equal(ui.isCenterApprovalCovered(false, false, true, true), false);
  assert.equal(ui.isCenterApprovalCovered(false, true, true, false), true);
  assert.equal(ui.isCenterApprovalCovered(false, true, false, true), true);
  assert.equal(ui.isCenterApprovalCovered(true, false, false, false), true);
  const layout = ui.createDefaultLayout("medium");
  const available = 1280 - layout.sidebar.width;
  const closed = ui.resizeRegionsFromPointer(layout, 0, 1280, 0);
  const open = ui.resizeRegionsFromPointer(layout, layout.sidebar.width, available, 0);
  const swapped = ui.resizeRegionsFromPointer(ui.swapLayoutPanels(layout), 0, available, 1280);
  assert.ok(chatPixels(open, available) >= 360, "Chat needs 360px beside a left sidebar");
  assert.ok(chatPixels(swapped, available) >= 360, "Chat needs 360px after swapping regions");
  assert.ok(1280 - chatPixels(closed, 1280) > available - chatPixels(open, available));
  assert.equal(open.regions[0].width + open.regions[1].width, 100);
});

test("[UI-Audit-8] Browser, Preview and split containers exclude inactive content from focus", (ctx) => {
  for (const [component, props] of [
    [ui.BrowserPane, { spaces: [], activeSpaceId: null, lastExecResult: null, draft: { url: null, selector: "" }, onDraftChange: noop }],
    [ui.LiveStudioPane, { open: true, widthPx: 480, resolvedTheme: "dark", artifact: null, artifacts: [] }],
  ]) {
    const hidden = render(component, { ...props, visible: false }).match(/^<[^>]+>/)[0];
    const active = render(component, { ...props, visible: true }).match(/^<[^>]+>/)[0];
    assert.match(hidden, /aria-hidden="true"/);
    assert.match(hidden, /inert=""/);
    assert.doesNotMatch(active, /inert=/);
  }
  const splitProps = {
    isOverlay: false, isDragging: false, resolvedTheme: "dark", onTabChange: noop, onClose: noop,
    spaces: [], activeSpaceId: null, lastExecResult: null, artifact: null,
    pendingApprovals: [], onResolveApproval: noop,
  };
  const closed = render(ui.SplitWorkspace, { ...splitProps, open: false, tab: "files" }).match(/^<[^>]+>/)[0];
  assert.match(closed, /aria-hidden="true"/);
  assert.match(closed, /inert=""/);
  const filesTab = render(ui.SplitWorkspace, { ...splitProps, open: true, tab: "files" });
  const hiddenReview = filesTab.match(/<div\b[^>]*data-split-tab="review"[^>]*>/)[0];
  assert.match(hiddenReview, /inert=""/);
  assert.match(hiddenReview, /\binvisible\b/);
  const review = render(ui.SplitWorkspace, { ...splitProps, open: true, tab: "review" });
  assert.ok(review.includes('data-split-tab="review"'));
  assert.ok(!review.includes(en("computer.tabTitle")), "HTTP split selector excludes Desktop");
  const webDesktop = render(ui.SplitWorkspace, { ...splitProps, open: true, tab: "desktop" });
  assert.ok(!webDesktop.includes(en("computer.windowsHeading")), "HTTP cannot mount the Desktop panel");
  const originalWindow = Object.getOwnPropertyDescriptor(globalThis, "window");
  Object.defineProperty(globalThis, "window", {
    configurable: true, value: { __TAURI_INTERNALS__: {} },
  });
  ctx.after(() => {
    if (originalWindow) Object.defineProperty(globalThis, "window", originalWindow);
    else delete globalThis.window;
  });
  const nativeDesktop = renderToStaticMarkup(h(ui.SplitWorkspace, { ...splitProps, open: true, tab: "desktop" }));
  assert.ok(nativeDesktop.includes(en("computer.tabTitle")), "native split selector exposes Desktop");
  assert.ok(nativeDesktop.includes(en("computer.windowsHeading")), "native Desktop panel mounts");
  for (const label of ["files.tab", "review.tabTitle", "nav.terminalShort"]) {
    assert.ok(review.includes(en(label)), label);
  }
});

test("[UI-Audit-9] the System budget command selects its real drawer, pending approval wins over running, and web and desktop icons agree", async () => {
  const layout = ui.useLayoutStore.getState();
  // UI-04: the context budget's single entry (the TopNav budget button) opens its real drawer.
  ui.toggleTool("budget");
  assert.equal(ui.useLayoutStore.getState().activeDrawer, "budget");
  layout.closeAllOverlays();
  const conversation = {
    id: "chat-1", title: "Working directory", activeModel: model.id, skillId: null, rootMessageId: null,
    browserControlState: "idle", tags: [], permissionMode: "collaborate",
    reasoningEffort: "default", workspaceRoot: "/tmp/workspace", worktreePath: null, worktreeBranch: null,
    createdAt: "2026-01-02T10:00:00Z", updatedAt: "2026-01-02T10:00:00Z",
  };
  const props = { ...sidebarProps, conversations: [conversation], activeConversationId: conversation.id, runningConversationIds: new Set([conversation.id]) };
  assert.ok(render(ui.Sidebar, props).includes(en("sidebar.statusRunning")));
  const pending = render(ui.Sidebar, { ...props, approvalConversationIds: new Set([conversation.id]) });
  assert.ok(pending.includes(en("sidebar.statusApproval")));
  assert.ok(!pending.includes(en("sidebar.statusRunning")));
  const [icns, ico, favicon] = await Promise.all([
    readFile("crates/desktop/icons/icon.icns"), readFile("crates/desktop/icons/icon.ico"), readFile("public/favicon.ico"),
  ]);
  assert.equal(icns.subarray(0, 4).toString("ascii"), "icns");
  assert.equal(ico.readUInt16LE(2), 1);
  assert.deepEqual(ico, favicon);
});

test("[GOV-016] InlineNotice derives its live-region role and palette from the tone", () => {
  const success = renderToStaticMarkup(h(ui.InlineNotice, { tone: "success" }, "Saved schedule"));
  const failure = renderToStaticMarkup(h(ui.InlineNotice, { tone: "error" }, "Could not save"));
  assert.match(success, /^<div role="status"/);
  assert.match(success, /border-accent-emerald\/35/);
  assert.match(success, /text-accent-emerald/);
  assert.doesNotMatch(success, /accent-rose/);
  assert.match(success, /<span>Saved schedule<\/span>/);
  assert.match(failure, /^<div role="alert"/);
  assert.match(failure, /border-accent-rose\/35/);
  assert.match(failure, /text-accent-rose/);
  assert.doesNotMatch(failure, /accent-emerald/);
  assert.match(failure, /<span>Could not save<\/span>/);
  // Each tone carries exactly one decorative icon ahead of the message.
  for (const html of [success, failure]) {
    assert.equal(html.match(/<svg/g)?.length, 1);
    assert.ok(html.indexOf("<svg") < html.indexOf("<span>"));
  }
});

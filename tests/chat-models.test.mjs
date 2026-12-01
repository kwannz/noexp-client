import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { bundleAndImport, bundleHarness } from "./helpers/ssr.mjs";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-stage3-chat-models");

function loadTsModule(entryRelPath, outFileName) {
  return bundleAndImport(outDir, entryRelPath, outFileName);
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[U-17] dark mode --accent-rose-soft uses valid comma-separated rgba syntax", async () => {
  const css = await readFile(path.join(rootDir, "src/index.css"), "utf8");
  assert.doesNotMatch(
    css,
    /rgba\(\s*\d+\s*,\s*\d+\s+\d+/,
    "rgba() must not mix commas and space-separated RGB channels",
  );
  assert.match(
    css,
    /--accent-rose-soft:\s*rgba\(\s*244\s*,\s*120\s*,\s*124\s*,\s*0\.15\s*\);/,
    ".dark --accent-rose-soft must have valid rgba(244, 120, 124, 0.15)",
  );
});

test("[U-18] sidebar rename Escape cancels without subsequent onBlur committing", async () => {
  const { createRenameGuard } = await loadTsModule(
    "src/features/sidebar/renameGuard.ts",
    "renameGuard.mjs",
  );
  const committed = [];
  const guard = createRenameGuard();

  // Case 1: Escape followed immediately by blur -> must NOT commit
  guard.begin();
  guard.cancel();
  guard.commitIfActive("conv-1", "Accidental New Title", (id, title) => {
    committed.push({ id, title });
  });
  assert.equal(committed.length, 0);

  // Case 2: Enter followed immediately by blur -> commits exactly ONCE
  guard.begin();
  guard.commitIfActive("conv-1", "  Confirmed Title  ", (id, title) => {
    committed.push({ id, title });
  });
  guard.commitIfActive("conv-1", "  Confirmed Title  ", (id, title) => {
    committed.push({ id, title });
  });
  assert.deepEqual(committed, [{ id: "conv-1", title: "Confirmed Title" }]);

  // Case 3: Plain blur without Escape -> commits cleanly
  guard.begin();
  guard.commitIfActive("conv-2", "Blur Title", (id, title) => {
    committed.push({ id, title });
  });
  assert.equal(committed.length, 2);
});

test("[U-08] sidebar shortcut hint uses platform-aware formatShortcut instead of hardcoded ⌘", async () => {
  const [{ formatShortcut }, sidebarHarness] = await Promise.all([
    loadTsModule("src/ui/platform.ts", "platform.mjs"),
    bundleHarness(
      outDir,
      "sidebar-shortcut-harness",
      [
        `export { Sidebar } from "@/features/sidebar/Sidebar";`,
        `export { I18nProvider } from "@/core/i18n";`,
      ],
      { liveZustand: true },
    ),
  ]);

  const origNavigator = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  try {
    Object.defineProperty(globalThis, "navigator", {
      value: { platform: "Win32", userAgent: "Windows NT 10.0" },
      configurable: true,
    });
    assert.equal(formatShortcut("⌘⇧O", "Ctrl+Shift+O"), "Ctrl+Shift+O");
    const winHtml = renderToStaticMarkup(
      React.createElement(
        sidebarHarness.I18nProvider,
        null,
        React.createElement(sidebarHarness.Sidebar, {
          open: true,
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
        }),
      ),
    );
    assert.ok(winHtml.includes("Ctrl+Shift+O"), "Sidebar must render Windows shortcut on Win32");
    assert.equal(winHtml.includes("⌘⇧O"), false, "Sidebar must not render hardcoded ⌘⇧O on Win32");

    Object.defineProperty(globalThis, "navigator", {
      value: { platform: "MacIntel", userAgent: "Macintosh" },
      configurable: true,
    });
    assert.equal(formatShortcut("⌘⇧O", "Ctrl+Shift+O"), "⌘⇧O");
  } finally {
    if (origNavigator) {
      Object.defineProperty(globalThis, "navigator", origNavigator);
    }
  }
});

test("[D-14] export filename preserves CJK/Unicode titles and strips only unsafe path characters", async () => {
  const { sanitizeFilename, buildExportFilename } = await loadTsModule(
    "src/ui/download.ts",
    "download.mjs",
  );

  // Two different Chinese titles must produce distinct non-empty filenames
  const f1 = buildExportFilename("架构评审记录", "md", {
    fallback: "noexp-conversation",
    uniqueSuffix: "1111aaaa",
  });
  const f2 = buildExportFilename("用户访谈总结", "md", {
    fallback: "noexp-conversation",
    uniqueSuffix: "2222bbbb",
  });
  assert.equal(f1, "架构评审记录.md");
  assert.equal(f2, "用户访谈总结.md");
  assert.notEqual(f1, f2);

  // Path-illegal characters are replaced, Unicode letters/numbers preserved
  assert.equal(
    sanitizeFilename("项目/计划:2026?*<v2>"),
    "项目-计划-2026-v2",
  );
  // Path traversal stripped safely
  assert.equal(sanitizeFilename("../../etc/passwd"), "etc-passwd");
  // Pure punctuation falls back cleanly with unique suffix to avoid collisions
  assert.equal(
    buildExportFilename("???///***", "md", {
      fallback: "noexp-conversation",
      uniqueSuffix: "abcd1234",
    }),
    "noexp-conversation-abcd1234.md",
  );
  // Windows reserved device names fall back safely
  assert.equal(sanitizeFilename("CON", "noexp-export"), "noexp-export");
});

test("[D-06] deleting last search match does not create a spurious new conversation", async () => {
  const { resolvePostDeleteAction } = await loadTsModule(
    "src/features/sidebar/store.ts",
    "sidebarStore.mjs",
  );

  // Deleting last matching item under active search with other conversations in DB -> select existing, never create
  assert.deepEqual(
    resolvePostDeleteAction({
      deletedId: "c-match",
      activeConvId: "c-match",
      searchQuery: "invoice",
      remainingInCurrentView: [],
      remainingUnfiltered: [{ id: "c-other" }],
    }),
    { type: "select", conversationId: "c-other" },
  );

  // Deleting last matching item under active search even if DB empty -> clear active, never auto-create while searching
  assert.deepEqual(
    resolvePostDeleteAction({
      deletedId: "c-match",
      activeConvId: "c-match",
      searchQuery: "invoice",
      remainingInCurrentView: [],
      remainingUnfiltered: [],
    }),
    { type: "clear-active" },
  );

  // Outside search, deleting the very last conversation -> create-new
  assert.deepEqual(
    resolvePostDeleteAction({
      deletedId: "c-only",
      activeConvId: "c-only",
      searchQuery: "   ",
      remainingInCurrentView: [],
      remainingUnfiltered: [],
    }),
    { type: "create-new" },
  );

  // Deleting a non-active conversation -> keep-active
  assert.deepEqual(
    resolvePostDeleteAction({
      deletedId: "c-bg",
      activeConvId: "c-active",
      searchQuery: "invoice",
      remainingInCurrentView: [],
    }),
    { type: "keep-active" },
  );
});

test("[D-05] conversation deletion is staged with an undo window before committing IPC delete", async () => {
  const sidebarHarness = await bundleHarness(
    outDir,
    "sidebar-d05-harness",
    [
      `export { Sidebar } from "@/features/sidebar/Sidebar";`,
      `export { useSidebarStore } from "@/features/sidebar/store";`,
      `export { I18nProvider, createTranslator } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );
  const { useSidebarStore } = sidebarHarness;

  let committedIds = [];
  let restoredIds = [];

  // 1. Stage delete and Undo before timer fires -> IPC commit MUST NOT run, restore MUST run
  useSidebarStore.getState().stageDelete({
    id: "conv-undo",
    title: "Important Thread",
    wasActive: true,
    delayMs: 5000,
    onCommit: async () => {
      committedIds.push("conv-undo");
    },
    onRestore: async () => {
      restoredIds.push("conv-undo");
    },
  });

  assert.equal(useSidebarStore.getState().pendingDelete?.id, "conv-undo");
  assert.equal(committedIds.length, 0);

  // Sidebar renders undo banner while pendingDelete is active
  const tEn = sidebarHarness.createTranslator("en");
  const undoBannerHtml = renderToStaticMarkup(
    React.createElement(
      sidebarHarness.I18nProvider,
      null,
      React.createElement(sidebarHarness.Sidebar, {
        open: true,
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
      }),
    ),
  );
  assert.ok(
    undoBannerHtml.includes("Important Thread"),
    "Sidebar undo banner must display pending deleted conversation title",
  );

  const undone = await useSidebarStore.getState().undoDelete();
  assert.equal(undone, true);
  assert.equal(useSidebarStore.getState().pendingDelete, null);
  assert.deepEqual(committedIds, []);
  assert.deepEqual(restoredIds, ["conv-undo"]);

  // 2. Stage delete A, then immediately stage delete B -> A commits immediately, B stays undoable
  useSidebarStore.getState().stageDelete({
    id: "conv-a",
    title: "Thread A",
    wasActive: false,
    delayMs: 5000,
    onCommit: async () => {
      committedIds.push("conv-a");
    },
    onRestore: async () => {
      restoredIds.push("conv-a");
    },
  });
  useSidebarStore.getState().stageDelete({
    id: "conv-b",
    title: "Thread B",
    wasActive: false,
    delayMs: 30,
    onCommit: async () => {
      committedIds.push("conv-b");
    },
    onRestore: async () => {
      restoredIds.push("conv-b");
    },
  });

  // Wait briefly for conv-b's 30ms timer to expire
  await new Promise((r) => setTimeout(r, 80));
  assert.deepEqual(committedIds, ["conv-a", "conv-b"]);
  assert.equal(useSidebarStore.getState().pendingDelete, null);
});

test("[D-11] model palette search Enter selects matched models only and never registers arbitrary strings", async () => {
  const { resolvePaletteEnter } = await loadTsModule(
    "src/features/models/paletteLogic.ts",
    "paletteLogic.mjs",
  );

  const models = [
    { id: "claude-sonnet-4", name: "Claude Sonnet 4" },
    { id: "gpt-4o", name: "GPT-4o" },
  ];

  assert.deepEqual(resolvePaletteEnter(models, 0), {
    type: "select",
    modelId: "claude-sonnet-4",
  });
  assert.deepEqual(resolvePaletteEnter(models, 1), {
    type: "select",
    modelId: "gpt-4o",
  });
  assert.deepEqual(resolvePaletteEnter(models, 5), {
    type: "select",
    modelId: "claude-sonnet-4",
  });
  assert.deepEqual(resolvePaletteEnter([], 0), { type: "noop" });
});

test("[U-15] model palette ignores bubbled keydown from inline buttons", async () => {
  const { shouldRowHandleActivationKey } = await loadTsModule(
    "src/features/models/paletteLogic.ts",
    "paletteLogicU15.mjs",
  );

  const rowEl = { tagName: "DIV" };
  const pinBtnEl = { tagName: "BUTTON" };

  assert.equal(
    shouldRowHandleActivationKey({
      key: "Enter",
      target: rowEl,
      currentTarget: rowEl,
    }),
    true,
  );
  assert.equal(
    shouldRowHandleActivationKey({
      key: " ",
      target: rowEl,
      currentTarget: rowEl,
    }),
    true,
  );
  assert.equal(
    shouldRowHandleActivationKey({
      key: "Enter",
      target: pinBtnEl,
      currentTarget: rowEl,
    }),
    false,
  );
  assert.equal(
    shouldRowHandleActivationKey({
      key: " ",
      target: pinBtnEl,
      currentTarget: rowEl,
    }),
    false,
  );
});

test("[D-12] retry popover Enter selects top matched model and never sends partial filter text", async () => {
  const { resolveRetryEnterModel } = await loadTsModule(
    "src/features/chat/retryLogic.ts",
    "retryLogic.mjs",
  );

  const matched = [
    { id: "claude-sonnet-4", name: "Claude Sonnet 4" },
    { id: "claude-opus-4", name: "Claude Opus 4" },
  ];

  assert.equal(resolveRetryEnterModel(matched), "claude-sonnet-4");
  assert.equal(resolveRetryEnterModel([]), null);
});

test("[U-02] retry action provides 1-click same-model retry alongside model-switch dropdown", async () => {
  const retryHarness = await bundleHarness(
    outDir,
    "retry-popover-u02",
    [
      `export { resolveQuickRetryModel } from "@/features/chat/retryLogic";`,
      `export { RetryModelPopover } from "@/features/chat/RetryModelPopover";`,
      `export { I18nProvider, createTranslator } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );

  assert.equal(
    retryHarness.resolveQuickRetryModel("claude-sonnet-4", [{ id: "gpt-4o" }]),
    "claude-sonnet-4",
  );
  assert.equal(
    retryHarness.resolveQuickRetryModel(null, [{ id: "gpt-4o" }]),
    "gpt-4o",
  );
  assert.equal(retryHarness.resolveQuickRetryModel("", []), null);

  const tEn = retryHarness.createTranslator("en");
  const html = renderToStaticMarkup(
    React.createElement(
      retryHarness.I18nProvider,
      null,
      React.createElement(retryHarness.RetryModelPopover, {
        models: [
          {
            id: "claude-sonnet-4",
            name: "Claude Sonnet 4",
            provider: "claude",
            contextWindow: 200000,
            billingMultiplier: 1,
            inputPricePer1k: 0.003,
            outputPricePer1k: 0.015,
            isEstimated: false,
            tags: [],
          },
        ],
        currentModel: "claude-sonnet-4",
        onSelect: () => {},
        onOpenChange: () => {},
      }),
    ),
  );
  const escapedLabel = tEn("chat.switchModelRetry").replaceAll("&", "&amp;");
  assert.ok(
    html.includes(`aria-label="${escapedLabel}"`) && html.includes('aria-haspopup="menu"'),
    "Model switcher chevron must render as distinct secondary button",
  );
});

test("[U-07] handleNewChat reuses an already-empty active conversation with matching preset", async () => {
  const { shouldReuseEmptyConversation } = await loadTsModule(
    "src/features/chat/store.ts",
    "chatStoreU07.mjs",
  );

  const emptyTree = {
    conversation: { id: "c1", skillId: null },
    activePath: [],
    nodes: {},
  };
  const nonEmptyTree = {
    conversation: { id: "c2", skillId: null },
    activePath: [{ id: "m1" }],
    nodes: { m1: { id: "m1" } },
  };
  const presetTree = {
    conversation: { id: "c3", skillId: "coder" },
    activePath: [],
    nodes: {},
  };

  assert.equal(shouldReuseEmptyConversation(emptyTree, null), true);
  assert.equal(shouldReuseEmptyConversation(emptyTree, "coder"), false);
  assert.equal(shouldReuseEmptyConversation(presetTree, "coder"), true);
  assert.equal(shouldReuseEmptyConversation(nonEmptyTree, null), false);
  assert.equal(shouldReuseEmptyConversation(null, null), false);
});

test("[U-01] isGatewayConfigured accurately distinguishes unconfigured, keychain-backed, and local loopback gateways", async () => {
  const { isGatewayConfigured } = await loadTsModule(
    "src/features/chat/store.ts",
    "chatStoreU01.mjs",
  );

  assert.equal(isGatewayConfigured(null), false);
  assert.equal(
    isGatewayConfigured({
      gatewayBaseUrl: "   ",
      apiKey: "sk-123",
      hasApiKey: true,
    }),
    false,
  );
  assert.equal(
    isGatewayConfigured({
      gatewayBaseUrl: "https://api.openai.com/v1",
      apiKey: "",
      hasApiKey: false,
    }),
    false,
  );
  assert.equal(
    isGatewayConfigured({
      gatewayBaseUrl: "https://api.openai.com/v1",
      apiKey: "",
      hasApiKey: true,
    }),
    true,
  );
  assert.equal(
    isGatewayConfigured({
      gatewayBaseUrl: "http://127.0.0.1:11434/v1",
      apiKey: "",
      hasApiKey: false,
    }),
    true,
  );
});

test("[D-03] clicking a quick starter prompt protects in-progress composer draft and Composer renders Restore bar", async () => {
  const draftHarness = await bundleHarness(
    outDir,
    "composer-d03-harness",
    [
      `export { resolveQuickPromptClick, useChatStore } from "@/features/chat/store";`,
      `export { Composer } from "@/features/chat/Composer";`,
      `export { I18nProvider, createTranslator } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );

  assert.equal(
    draftHarness.resolveQuickPromptClick({ currentDraft: "   " }),
    "run-immediately",
  );
  assert.equal(
    draftHarness.resolveQuickPromptClick({ currentDraft: "My carefully written prompt" }),
    "confirm-with-draft",
  );

  draftHarness.useChatStore.getState().stashDraft("My carefully written prompt");
  assert.equal(
    draftHarness.useChatStore.getState().stashedDraft,
    "My carefully written prompt",
  );

  const tEn = draftHarness.createTranslator("en");
  const html = renderToStaticMarkup(
    React.createElement(
      draftHarness.I18nProvider,
      null,
      React.createElement(draftHarness.Composer, {
        value: "",
        onChange: () => {},
        activeModel: null,
        attachments: [],
        onAddAttachments: () => {},
        onRemoveAttachment: () => {},
        enableBrowser: false,
        onToggleBrowser: () => {},
        presets: [],
        spaces: [],
        activePreset: null,
        onSelectPreset: () => {},
        onClearPreset: () => {},
        isStreaming: false,
        isEnhancing: false,
        harnessPhase: "idle",
        phaseDetail: null,
        onEnhancePrompt: () => {},
        onSend: () => {},
        onCancel: () => {},
      }),
    ),
  );
  assert.ok(html.includes(tEn("chat.restoreDraft")));

  draftHarness.useChatStore.getState().clearStashedDraft();
  assert.equal(draftHarness.useChatStore.getState().stashedDraft, null);
});

test("[D-08] enhancing a prompt stores original draft for 1-click undo", async () => {
  const { useChatStore } = await loadTsModule(
    "src/features/chat/store.ts",
    "chatStoreD08.mjs",
  );

  useChatStore.getState().setEnhancedSnapshot({
    originalPrompt: "fix login bug",
    enhancedPrompt: "Please investigate and fix the authentication bug in login.",
    usedGateway: true,
  });
  assert.equal(
    useChatStore.getState().enhancedSnapshot?.originalPrompt,
    "fix login bug",
  );
  useChatStore.getState().setEnhancedSnapshot(null);
  assert.equal(useChatStore.getState().enhancedSnapshot, null);
});

test("[D-09] voice dictation merges transcripts incrementally without clobbering manual edits", async () => {
  const { createVoiceMergeState, mergeVoiceRecognitionResults } =
    await loadTsModule("src/features/chat/voiceMerge.ts", "voiceMerge.mjs");

  let state = createVoiceMergeState();

  let value = "Initial note";
  let step = mergeVoiceRecognitionResults(
    value,
    [{ isFinal: false, 0: { transcript: "hello" } }],
    state,
  );
  value = step.nextValue;
  state = step.nextState;
  assert.equal(value, "Initial note hello");

  value = `URGENT: ${value} (please)`;
  step = mergeVoiceRecognitionResults(
    value,
    [{ isFinal: true, 0: { transcript: "hello world" } }],
    state,
  );
  value = step.nextValue;
  state = step.nextState;
  assert.equal(value, "URGENT: Initial note hello world (please)");
  assert.equal(state.committedCount, 1);
  assert.equal(state.activeInterim, null);

  value = `${value}!`;
  step = mergeVoiceRecognitionResults(
    value,
    [
      { isFinal: true, 0: { transcript: "hello world" } },
      { isFinal: false, 0: { transcript: "thanks" } },
    ],
    state,
  );
  value = step.nextValue;
  state = step.nextState;
  assert.equal(value, "URGENT: Initial note hello world (please)! thanks");
});

test("[D-13] attachments enforce per-file/total/count limits and surface read errors without dropping valid files", async () => {
  const {
    MAX_ATTACHMENT_BYTES,
    MAX_TOTAL_ATTACHMENT_BYTES,
    MAX_ATTACHMENT_COUNT,
    processAttachmentFiles,
  } = await loadTsModule("src/features/chat/attachments.ts", "attachments.mjs");

  assert.ok(MAX_ATTACHMENT_BYTES > 0);
  assert.ok(MAX_TOTAL_ATTACHMENT_BYTES >= MAX_ATTACHMENT_BYTES);
  assert.ok(MAX_ATTACHMENT_COUNT > 0);

  const okFile = { name: "notes.md", type: "text/markdown", size: 2048 };
  const hugeFile = {
    name: "movie.mp4",
    type: "video/mp4",
    size: MAX_ATTACHMENT_BYTES + 1,
  };
  const brokenFile = { name: "corrupt.png", type: "image/png", size: 1024 };

  const res = await processAttachmentFiles(
    [okFile, hugeFile, brokenFile],
    [],
    async (f) => {
      if (f.name === "corrupt.png") {
        throw new Error("Permission denied");
      }
      return {
        id: `att-${f.name}`,
        kind: f.type.startsWith("image/") ? "image" : "file",
        name: f.name,
        mimeType: f.type,
        dataUrlOrPath: "data:text/plain;base64,QQ==",
        sizeBytes: f.size,
      };
    },
  );

  assert.equal(res.accepted.length, 1);
  assert.equal(res.accepted[0].name, "notes.md");
  assert.equal(res.errors.length, 2);
  assert.match(res.errors[0], /movie\.mp4/);
  assert.match(res.errors[1], /corrupt\.png/);

  const existingMax = Array.from({ length: MAX_ATTACHMENT_COUNT }, (_, i) => ({
    sizeBytes: 100,
    id: `e-${i}`,
  }));
  const overCount = await processAttachmentFiles(
    [okFile],
    existingMax,
    async () => {
      throw new Error("should not read over-count file");
    },
  );
  assert.equal(overCount.accepted.length, 0);
  assert.equal(overCount.errors.length, 1);
});

test("[U-05] streaming phase labels come from single src/ui/phase.ts source without contradictory duplicate banners", async () => {
  const { getRunPhaseLabel, shouldShowComposerPhaseChip } = await loadTsModule(
    "src/ui/phase.ts",
    "phase.mjs",
  );

  assert.equal(getRunPhaseLabel("compiling_prompt"), "Preparing context");
  assert.equal(getRunPhaseLabel("executing_tool"), "Running tool");
  assert.equal(getRunPhaseLabel("self_healing"), "Retrying connection");
  assert.equal(getRunPhaseLabel("awaiting_approval"), "Waiting for confirmation");
  assert.equal(
    getRunPhaseLabel("streaming", { hasContent: false, hasReasoning: true }),
    "Thinking",
  );
  assert.equal(
    getRunPhaseLabel("streaming", { hasContent: true, hasReasoning: true }),
    "Generating response",
  );
  assert.equal(
    getRunPhaseLabel("streaming", { hasContent: false, hasReasoning: false }),
    "Waiting for response",
  );

  assert.equal(shouldShowComposerPhaseChip("compiling_prompt", true), false);
  assert.equal(shouldShowComposerPhaseChip("streaming", true), false);
  assert.equal(shouldShowComposerPhaseChip("executing_tool", true), false);
  assert.equal(shouldShowComposerPhaseChip("self_healing", true), false);
  assert.equal(shouldShowComposerPhaseChip("awaiting_approval", true), true);
  assert.equal(shouldShowComposerPhaseChip("cancelled", false), true);
  assert.equal(shouldShowComposerPhaseChip("failed", false), true);
  assert.equal(shouldShowComposerPhaseChip("idle", false), false);
  assert.equal(shouldShowComposerPhaseChip("completed", false), false);
});

test("[R-11] exclusive Stage 3B files have zero error-swallowing or forbidden UI-term warnings and complete i18n keys", async () => {
  const { runAllChecks } = await import("../scripts/check.mjs");
  const report = await runAllChecks(rootDir);

  const ownedPrefixes = [
    "src/features/chat/",
    "src/features/sidebar/",
    "src/features/models/",
    "src/app/useWorkspaceActions.ts",
    "src/app/useModelCatalog.ts",
    "src/ui/ime.ts",
    "src/ui/format.ts",
    "src/ui/clipboard.ts",
    "src/ui/platform.ts",
    "src/ui/utils.ts",
    "src/ui/download.ts",
    "src/ui/phase.ts",
    "src/index.css",
  ];
  const isOwned = (file) =>
    ownedPrefixes.some((p) => file === p || file.startsWith(p));

  const swallowHits = (
    report.checks["swallow-or-placeholder"]?.findings ?? []
  ).filter((f) => isOwned(f.file));
  assert.deepEqual(
    swallowHits,
    [],
    "Owned Stage 3B files must have zero empty catch / error-swallowing findings",
  );

  const termHits = (
    report.checks["ui-internal-terms"]?.findings ?? []
  ).filter((f) => isOwned(f.file));
  assert.deepEqual(
    termHits,
    [],
    "Owned Stage 3B files must have zero forbidden UI terms (Prism/HITL/harness/offload)",
  );

  const isolationHits = report.checks["feature-isolation"]?.findings ?? [];
  assert.deepEqual(isolationHits, [], "Feature isolation must remain 0 errors");

  const [enMod, zhCnMod, zhTwMod] = await Promise.all([
    loadTsModule("src/core/i18n/en.ts", "i18nEn.mjs"),
    loadTsModule("src/core/i18n/zh-CN.ts", "i18nZhCn.mjs"),
    loadTsModule("src/core/i18n/zh-TW.ts", "i18nZhTw.mjs"),
  ]);
  const enKeys = Object.keys(enMod.en).sort();
  assert.ok(enKeys.includes("chat.undoEnhance"), "merged en.ts must contain Stage 3B keys");
  assert.ok(enKeys.includes("sidebar.deletedUndo"), "merged en.ts must contain sidebar undo keys");
  assert.deepEqual(Object.keys(zhCnMod.zhCN).sort(), enKeys);
  assert.deepEqual(Object.keys(zhTwMod.zhTW).sort(), enKeys);
});

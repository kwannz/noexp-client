import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-stage3-chat-models");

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
  return import(`${path.join(outDir, outFileName)}?t=${Date.now()}-${Math.random()}`);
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
  const sidebarSrc = await readFile(
    path.join(rootDir, "src/features/sidebar/Sidebar.tsx"),
    "utf8",
  );
  assert.doesNotMatch(
    sidebarSrc,
    /if\s*\(\s*e\.key\s*===\s*"Escape"\s*\)\s*setEditingId\s*\(\s*null\s*\)/,
    "Escape must go through a cancel guard so unmount/onBlur cannot commit",
  );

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
  const sidebarSrc = await readFile(
    path.join(rootDir, "src/features/sidebar/Sidebar.tsx"),
    "utf8",
  );
  assert.match(
    sidebarSrc,
    /formatShortcut\s*\(\s*"⌘⇧O"\s*,\s*"Ctrl\+Shift\+O"\s*\)/,
    "Sidebar must format New Chat shortcut via formatShortcut",
  );
  assert.doesNotMatch(
    sidebarSrc,
    />\s*⌘⇧O\s*</,
    "Sidebar must not hardcode macOS ⌘⇧O glyph directly in JSX",
  );

  const { formatShortcut } = await loadTsModule(
    "src/ui/platform.ts",
    "platform.mjs",
  );
  const origNavigator = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  try {
    Object.defineProperty(globalThis, "navigator", {
      value: { platform: "Win32", userAgent: "Windows NT 10.0" },
      configurable: true,
    });
    assert.equal(formatShortcut("⌘⇧O", "Ctrl+Shift+O"), "Ctrl+Shift+O");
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

  // Both useWorkspaceActions and MarkdownMessage reuse shared download helper (Rule 5)
  const actionsSrc = await readFile(
    path.join(rootDir, "src/app/useWorkspaceActions.ts"),
    "utf8",
  );
  const mdSrc = await readFile(
    path.join(rootDir, "src/features/chat/MarkdownMessage.tsx"),
    "utf8",
  );
  assert.match(actionsSrc, /from\s+"@\/ui\/download"/);
  assert.doesNotMatch(actionsSrc, /prism-chat/);
  assert.doesNotMatch(actionsSrc, /replace\(\/\[\^a-z0-9\]/);
  assert.match(mdSrc, /from\s+"@\/ui\/download"/);
  assert.doesNotMatch(mdSrc, /replace\(\/\[\^a-z0-9\]/);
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

  const actionsSrc = await readFile(
    path.join(rootDir, "src/app/useWorkspaceActions.ts"),
    "utf8",
  );
  assert.match(actionsSrc, /resolvePostDeleteAction\s*\(/);
});

test("[D-05] conversation deletion is staged with an undo window before committing IPC delete", async () => {
  const { useSidebarStore } = await loadTsModule(
    "src/features/sidebar/store.ts",
    "sidebarStoreD05.mjs",
  );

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

  // Verify Sidebar renders undo banner and useWorkspaceActions stages delete
  const sidebarSrc = await readFile(
    path.join(rootDir, "src/features/sidebar/Sidebar.tsx"),
    "utf8",
  );
  const actionsSrc = await readFile(
    path.join(rootDir, "src/app/useWorkspaceActions.ts"),
    "utf8",
  );
  assert.match(sidebarSrc, /useSidebarStore/);
  assert.match(sidebarSrc, /undoDelete/);
  assert.match(actionsSrc, /stageDelete/);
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

  // Matching filter -> selects highlighted model
  assert.deepEqual(resolvePaletteEnter(models, 0), {
    type: "select",
    modelId: "claude-sonnet-4",
  });
  assert.deepEqual(resolvePaletteEnter(models, 1), {
    type: "select",
    modelId: "gpt-4o",
  });

  // Out-of-bounds cursor clamps safely
  assert.deepEqual(resolvePaletteEnter(models, 5), {
    type: "select",
    modelId: "claude-sonnet-4",
  });

  // No matching models (arbitrary typo / string) -> noop, NEVER registers a custom model
  assert.deepEqual(resolvePaletteEnter([], 0), { type: "noop" });

  // Verify ModelCommandPalette search Enter handler never invokes commitCustomModel
  const paletteSrc = await readFile(
    path.join(rootDir, "src/features/models/ModelCommandPalette.tsx"),
    "utf8",
  );
  const handleKeyDownMatch = paletteSrc.match(
    /const handleKeyDown\s*=\s*[\s\S]*?\n  \};/,
  );
  assert.ok(handleKeyDownMatch, "handleKeyDown must exist");
  assert.doesNotMatch(
    handleKeyDownMatch[0],
    /commitCustomModel/,
    "Search Enter must not call commitCustomModel on arbitrary input",
  );
  assert.match(paletteSrc, /resolvePaletteEnter\s*\(/);
});

test("[U-15] model palette resets cursor on query/filter change and ignores bubbled keydown from inline buttons", async () => {
  const { shouldRowHandleActivationKey } = await loadTsModule(
    "src/features/models/paletteLogic.ts",
    "paletteLogicU15.mjs",
  );

  const rowEl = { tagName: "DIV" };
  const pinBtnEl = { tagName: "BUTTON" };

  // Direct Enter/Space on the row activates selection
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
  // Bubbled Enter/Space from an inline Pin/Copy/Delete button MUST NOT trigger row selection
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

  const paletteSrc = await readFile(
    path.join(rootDir, "src/features/models/ModelCommandPalette.tsx"),
    "utf8",
  );
  assert.match(
    paletteSrc,
    /useEffect\(\(\)\s*=>\s*\{\s*setCursor\(0\);\s*\},\s*\[query,\s*activeFilter\]\)/,
    "Cursor must reset to 0 whenever query or activeFilter changes",
  );
  assert.match(paletteSrc, /shouldRowHandleActivationKey\s*\(/);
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

  // Half-typed "son" matching claude-sonnet-4 MUST pick claude-sonnet-4, NOT "son"
  assert.equal(resolveRetryEnterModel(matched), "claude-sonnet-4");
  // When nothing matches the typed prefix, Enter MUST return null (explicit button click required for custom ID)
  assert.equal(resolveRetryEnterModel([]), null);

  const popoverSrc = await readFile(
    path.join(rootDir, "src/features/chat/RetryModelPopover.tsx"),
    "utf8",
  );
  assert.doesNotMatch(
    popoverSrc,
    /if\s*\(\s*trimmed\s*&&\s*!hasExact\s*\)\s*\{\s*handleSelectModel\s*\(\s*trimmed\s*\)/,
    "Retry popover Enter must not send arbitrary partial filter text",
  );
  assert.match(popoverSrc, /resolveRetryEnterModel\s*\(/);
});

test("[U-02] retry action provides 1-click same-model retry alongside model-switch dropdown", async () => {
  const { resolveQuickRetryModel } = await loadTsModule(
    "src/features/chat/retryLogic.ts",
    "retryLogicU02.mjs",
  );

  assert.equal(
    resolveQuickRetryModel("claude-sonnet-4", [{ id: "gpt-4o" }]),
    "claude-sonnet-4",
  );
  assert.equal(
    resolveQuickRetryModel(null, [{ id: "gpt-4o" }]),
    "gpt-4o",
  );
  assert.equal(resolveQuickRetryModel("", []), null);

  const popoverSrc = await readFile(
    path.join(rootDir, "src/features/chat/RetryModelPopover.tsx"),
    "utf8",
  );
  assert.match(popoverSrc, /resolveQuickRetryModel\s*\(/);
  assert.match(
    popoverSrc,
    /aria-label=\{t\("chat\.switchModelRetry"\)\}/,
    "Model switcher chevron must be a distinct secondary button",
  );
});

test("[U-07] handleNewChat reuses an already-empty active conversation with matching preset", async () => {
  const { shouldReuseEmptyConversation } = await loadTsModule(
    "src/features/chat/store.ts",
    "chatStoreU07.mjs",
  );

  const emptyTree = {
    conversation: { id: "c1", presetId: null },
    activePath: [],
    nodes: {},
  };
  const nonEmptyTree = {
    conversation: { id: "c2", presetId: null },
    activePath: [{ id: "m1" }],
    nodes: { m1: { id: "m1" } },
  };
  const presetTree = {
    conversation: { id: "c3", presetId: "coder" },
    activePath: [],
    nodes: {},
  };

  // Already on an empty default chat -> reuse instead of creating a duplicate
  assert.equal(shouldReuseEmptyConversation(emptyTree, null), true);
  // Switching to a specific preset -> create/start fresh with that preset
  assert.equal(shouldReuseEmptyConversation(emptyTree, "coder"), false);
  // Already on empty chat with same preset -> reuse
  assert.equal(shouldReuseEmptyConversation(presetTree, "coder"), true);
  // Active chat has messages -> must create a new chat
  assert.equal(shouldReuseEmptyConversation(nonEmptyTree, null), false);
  // No active chat -> must create
  assert.equal(shouldReuseEmptyConversation(null, null), false);

  const actionsSrc = await readFile(
    path.join(rootDir, "src/app/useWorkspaceActions.ts"),
    "utf8",
  );
  assert.match(actionsSrc, /shouldReuseEmptyConversation\s*\(/);
});

test("[D-02] handleSend clears prompt and attachments only after ipc.sendMessage succeeds", async () => {
  const actionsSrc = await readFile(
    path.join(rootDir, "src/app/useWorkspaceActions.ts"),
    "utf8",
  );
  const sendBlock = actionsSrc.match(
    /const handleSend = async[\s\S]*?\n  \};/,
  );
  assert.ok(sendBlock, "handleSend must exist in useWorkspaceActions.ts");

  const body = sendBlock[0];
  const sendIpcIdx = body.indexOf("await ipc.sendMessage(");
  const clearPromptIdx = body.indexOf('setPrompt("")');
  const clearAttachmentsIdx = body.indexOf("setAttachments([])");

  assert.ok(sendIpcIdx > 0, "handleSend must call await ipc.sendMessage(...)");
  assert.ok(clearPromptIdx > 0, "handleSend must clear prompt on success");
  assert.ok(
    clearAttachmentsIdx > 0,
    "handleSend must clear attachments on success",
  );
  assert.ok(
    clearPromptIdx > sendIpcIdx,
    "setPrompt('') must happen AFTER await ipc.sendMessage succeeds so failed sends never lose draft",
  );
  assert.ok(
    clearAttachmentsIdx > sendIpcIdx,
    "setAttachments([]) must happen AFTER await ipc.sendMessage succeeds so failed sends never lose attachments",
  );
});

test("[U-01] handleSend blocks unconfigured gateway before IPC and never emits duplicate errors", async () => {
  const { isGatewayConfigured } = await loadTsModule(
    "src/features/chat/store.ts",
    "chatStoreU01.mjs",
  );

  // Null config or empty base URL -> not configured
  assert.equal(isGatewayConfigured(null), false);
  assert.equal(
    isGatewayConfigured({
      gatewayBaseUrl: "   ",
      apiKey: "sk-123",
      hasApiKey: true,
    }),
    false,
  );
  // Remote gateway without API key -> not configured
  assert.equal(
    isGatewayConfigured({
      gatewayBaseUrl: "https://api.openai.com/v1",
      apiKey: "",
      hasApiKey: false,
    }),
    false,
  );
  // Remote gateway with keychain-stored key (hasApiKey: true, apiKey: "") -> configured
  assert.equal(
    isGatewayConfigured({
      gatewayBaseUrl: "https://api.openai.com/v1",
      apiKey: "",
      hasApiKey: true,
    }),
    true,
  );
  // Local loopback gateway (e.g. Ollama) without API key -> configured
  assert.equal(
    isGatewayConfigured({
      gatewayBaseUrl: "http://127.0.0.1:11434/v1",
      apiKey: "",
      hasApiKey: false,
    }),
    true,
  );

  const actionsSrc = await readFile(
    path.join(rootDir, "src/app/useWorkspaceActions.ts"),
    "utf8",
  );
  const sendBlock = actionsSrc.match(/const handleSend = async[\s\S]*?\n  \};/);
  assert.ok(sendBlock);
  const guardIdx = sendBlock[0].indexOf("isGatewayConfigured(config)");
  const sendIpcIdx = sendBlock[0].indexOf("await ipc.sendMessage(");
  assert.ok(guardIdx > 0, "handleSend must check isGatewayConfigured(config)");
  assert.ok(
    guardIdx < sendIpcIdx,
    "Gateway check must execute BEFORE ipc.sendMessage to prevent double error",
  );
});

test("[D-03] clicking a quick starter prompt protects in-progress composer draft", async () => {
  const { resolveQuickPromptClick, useChatStore } = await loadTsModule(
    "src/features/chat/store.ts",
    "chatStoreD03.mjs",
  );

  // Empty draft -> runs immediately with no friction
  assert.equal(resolveQuickPromptClick({ currentDraft: "   " }), "run-immediately");
  // Non-empty draft -> requires explicit confirmation instead of silently wiping draft
  assert.equal(
    resolveQuickPromptClick({ currentDraft: "My carefully written prompt" }),
    "confirm-with-draft",
  );

  // Stashing & restoring draft in chat store
  useChatStore.getState().stashDraft("My carefully written prompt");
  assert.equal(
    useChatStore.getState().stashedDraft,
    "My carefully written prompt",
  );
  useChatStore.getState().clearStashedDraft();
  assert.equal(useChatStore.getState().stashedDraft, null);

  // Verify handleSend(overrideText) never clears prompt/attachments when overrideText is provided
  const actionsSrc = await readFile(
    path.join(rootDir, "src/app/useWorkspaceActions.ts"),
    "utf8",
  );
  assert.match(
    actionsSrc,
    /if\s*\(\s*!isOverrideSend\s*\)\s*\{\s*setPrompt\(""\);\s*setAttachments\(\[\]\);/,
    "handleSend with overrideText must keep composer draft & attachments intact",
  );

  // Verify ChatStream checks draft before invoking onQuickPrompt and Composer renders Restore bar
  const streamSrc = await readFile(
    path.join(rootDir, "src/features/chat/ChatStream.tsx"),
    "utf8",
  );
  const composerSrc = await readFile(
    path.join(rootDir, "src/features/chat/Composer.tsx"),
    "utf8",
  );
  assert.match(streamSrc, /resolveQuickPromptClick\s*\(/);
  assert.match(streamSrc, /stashDraft/);
  assert.match(composerSrc, /stashedDraft/);
  assert.match(composerSrc, /t\("chat\.restoreDraft"\)/);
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

  const actionsSrc = await readFile(
    path.join(rootDir, "src/app/useWorkspaceActions.ts"),
    "utf8",
  );
  const composerSrc = await readFile(
    path.join(rootDir, "src/features/chat/Composer.tsx"),
    "utf8",
  );
  assert.match(actionsSrc, /setEnhancedSnapshot\s*\(/);
  assert.match(composerSrc, /enhancedSnapshot/);
  assert.match(composerSrc, /t\("chat\.undoEnhance"\)/);
});

test("[D-09] voice dictation merges transcripts incrementally without clobbering manual edits", async () => {
  const { createVoiceMergeState, mergeVoiceRecognitionResults } =
    await loadTsModule("src/features/chat/voiceMerge.ts", "voiceMerge.mjs");

  let state = createVoiceMergeState();

  // User starts dictation with "Initial", then manually types " note" before speech arrives
  let value = "Initial note";
  let step = mergeVoiceRecognitionResults(
    value,
    [{ isFinal: false, 0: { transcript: "hello" } }],
    state,
  );
  value = step.nextValue;
  state = step.nextState;
  assert.equal(value, "Initial note hello");

  // User manually edits BOTH before and after the interim dictated span while still dictating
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

  // User manually appends "!" and speaks a second sentence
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

  // Verify Composer uses mergeVoiceRecognitionResults instead of voiceBaseValueRef overwrite
  const composerSrc = await readFile(
    path.join(rootDir, "src/features/chat/Composer.tsx"),
    "utf8",
  );
  assert.match(composerSrc, /mergeVoiceRecognitionResults/);
  assert.doesNotMatch(composerSrc, /voiceBaseValueRef/);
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

  // Valid file accepted even when sibling files fail validation or reading
  assert.equal(res.accepted.length, 1);
  assert.equal(res.accepted[0].name, "notes.md");
  // Both oversized and read-failed files produce explicit user-facing errors
  assert.equal(res.errors.length, 2);
  assert.match(res.errors[0], /movie\.mp4/);
  assert.match(res.errors[1], /corrupt\.png/);

  // Count limit enforced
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

  const composerSrc = await readFile(
    path.join(rootDir, "src/features/chat/Composer.tsx"),
    "utf8",
  );
  assert.match(composerSrc, /processAttachmentFiles/);
  assert.match(composerSrc, /attachmentError/);
});

test("[U-05] streaming phase labels come from single src/ui/phase.ts source without contradictory duplicate banners", async () => {
  const { getRunPhaseLabel, shouldShowComposerPhaseChip } = await loadTsModule(
    "src/ui/phase.ts",
    "phase.mjs",
  );

  // Consistent user-facing labels (no internal jargon)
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

  // Composer chip must NOT duplicate active streaming status already shown by LiveAgentTrace
  assert.equal(shouldShowComposerPhaseChip("compiling_prompt", true), false);
  assert.equal(shouldShowComposerPhaseChip("streaming", true), false);
  assert.equal(shouldShowComposerPhaseChip("executing_tool", true), false);
  assert.equal(shouldShowComposerPhaseChip("self_healing", true), false);
  // Action-required & terminal states still show cleanly
  assert.equal(shouldShowComposerPhaseChip("awaiting_approval", true), true);
  assert.equal(shouldShowComposerPhaseChip("cancelled", false), true);
  assert.equal(shouldShowComposerPhaseChip("failed", false), true);
  assert.equal(shouldShowComposerPhaseChip("idle", false), false);
  assert.equal(shouldShowComposerPhaseChip("completed", false), false);

  const composerSrc = await readFile(
    path.join(rootDir, "src/features/chat/Composer.tsx"),
    "utf8",
  );
  const traceSrc = await readFile(
    path.join(rootDir, "src/features/chat/ReasoningAndTrace.tsx"),
    "utf8",
  );
  const streamSrc = await readFile(
    path.join(rootDir, "src/features/chat/ChatStream.tsx"),
    "utf8",
  );

  assert.match(composerSrc, /from\s+"@\/ui\/phase"/);
  assert.doesNotMatch(composerSrc, /const PHASE_LABELS\b/);
  assert.match(traceSrc, /from\s+"@\/ui\/phase"/);
  assert.doesNotMatch(streamSrc, /Connecting to gateway…/);
  assert.doesNotMatch(streamSrc, /Retrying automatically…/);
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
    "src/core/i18n/chatModelsKeys.ts",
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

  // Verify merged Stage 3 i18n dictionaries have identical keys across en / zh-CN / zh-TW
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

test("[D-05] handleDeleteConversation avoids React reducer side-effects and uses live refs in delayed callbacks", async () => {
  const actionsSrc = await readFile(
    path.join(rootDir, "src/app/useWorkspaceActions.ts"),
    "utf8",
  );
  const delBlock = actionsSrc.match(
    /const handleDeleteConversation = async[\s\S]*?\n  \};/,
  );
  assert.ok(delBlock, "handleDeleteConversation must exist");
  const body = delBlock[0];

  // Must not extract state via synchronous side-effect inside setConversations updater
  assert.doesNotMatch(
    body,
    /remainingSnapshot\s*=\s*prev\.filter/,
    "Must not rely on synchronous side-effect inside setConversations reducer (React 18 batching race)",
  );
  // Delayed callbacks must read live refs instead of stale T=0 closure variables
  assert.match(body, /searchQueryRef\.current/);
  assert.match(body, /activeConvIdRef\.current\s*===\s*null/);
  assert.match(body, /useChatStore\.getState\(\)\.currentDraft\.trim\(\)/);
  assert.match(body, /handleNewChatRef\.current\(/);
  assert.doesNotMatch(body, /queryAtDelete/);
  assert.doesNotMatch(actionsSrc, /The Live Studio artifact/);
});

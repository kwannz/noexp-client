import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";
import { bundleHarness } from "./helpers/ssr.mjs";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-stage4-frontend");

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

test("[C-04] virtualized chat window bounds mounted DOM nodes for 1,000+ messages and supports variable heights", async () => {
  const { computeVirtualWindow, estimateMessageHeight } = await loadTsModule(
    "src/features/chat/virtualList.ts",
    "virtualList.mjs",
  );

  // Build 1,500 variable-length messages simulating a 1M-token conversation
  const messages = Array.from({ length: 1500 }, (_, i) => ({
    id: `msg-${i}`,
    content:
      i % 5 === 0
        ? "Line of long assistant response.\n".repeat(25)
        : `Short message #${i}`,
    reasoning: i % 10 === 0 ? "Chain of thought ".repeat(20) : null,
    attachments: [],
  }));

  const estimatedHeights = messages.map((m) => estimateMessageHeight(m));
  const measuredHeights = new Map([
    ["msg-0", 420],
    ["msg-750", 960],
    ["msg-1499", 540],
  ]);

  // 1. Top of conversation (viewport 800px)
  const topWin = computeVirtualWindow({
    itemIds: messages.map((m) => m.id),
    estimatedHeights,
    measuredHeights,
    scrollTop: 0,
    viewportHeight: 800,
    overscan: 4,
    gapPx: 24,
  });
  assert.ok(
    topWin.visibleIndices.length > 0 && topWin.visibleIndices.length <= 30,
    `Expected bounded constant DOM mount count at top, got ${topWin.visibleIndices.length}`,
  );
  assert.equal(topWin.topSpacerPx, 0);
  assert.ok(topWin.bottomSpacerPx > 10000);

  // 2. Middle of conversation (scrollTop near half of totalHeight)
  const midWin = computeVirtualWindow({
    itemIds: messages.map((m) => m.id),
    estimatedHeights,
    measuredHeights,
    scrollTop: Math.floor(topWin.totalHeight / 2),
    viewportHeight: 800,
    overscan: 4,
    gapPx: 24,
  });
  assert.ok(
    midWin.visibleIndices.length > 0 && midWin.visibleIndices.length <= 30,
    `Expected bounded constant DOM mount count in middle, got ${midWin.visibleIndices.length}`,
  );
  assert.ok(midWin.topSpacerPx > 10000);
  assert.ok(midWin.bottomSpacerPx > 10000);

  // 3. Bottom sticky tail (streaming bottom-follow)
  const tailWin = computeVirtualWindow({
    itemIds: messages.map((m) => m.id),
    estimatedHeights,
    measuredHeights,
    scrollTop: Math.max(0, topWin.totalHeight - 800),
    viewportHeight: 800,
    overscan: 4,
    gapPx: 24,
    stickyBottom: true,
  });
  assert.ok(
    tailWin.visibleIndices.includes(1499),
    "Sticky bottom window must always include the latest streaming message",
  );
  assert.ok(
    tailWin.visibleIndices.length <= 30,
    `Expected bounded constant DOM mount count at tail, got ${tailWin.visibleIndices.length}`,
  );

  // 4. Scaling check: 5,000 messages mounts the SAME bounded count as 1,500
  const hugeIds = Array.from({ length: 5000 }, (_, i) => `h-${i}`);
  const hugeHeights = Array.from({ length: 5000 }, () => 140);
  const hugeWin = computeVirtualWindow({
    itemIds: hugeIds,
    estimatedHeights: hugeHeights,
    measuredHeights: new Map(),
    scrollTop: 350000,
    viewportHeight: 800,
    overscan: 4,
    gapPx: 24,
  });
  assert.ok(
    hugeWin.visibleIndices.length <= 20,
    `5,000-message conversation must stay O(1) mounted nodes, got ${hugeWin.visibleIndices.length}`,
  );

  // 5. Verify ChatMessageItem & MarkdownMessage are actually wrapped in React.memo at runtime
  const [itemMod, mdMod] = await Promise.all([
    loadTsModule("src/features/chat/ChatMessageItem.tsx", "chatMsgItem-c04.mjs"),
    loadTsModule("src/features/chat/MarkdownMessage.tsx", "markdownMsg-c04.mjs"),
  ]);
  const REACT_MEMO_TYPE = Symbol.for("react.memo");
  assert.equal(
    itemMod.ChatMessageItem.$$typeof,
    REACT_MEMO_TYPE,
    "ChatMessageItem must be wrapped in React.memo",
  );
  assert.equal(
    mdMod.MarkdownMessage.$$typeof,
    REACT_MEMO_TYPE,
    "MarkdownMessage must be wrapped in React.memo",
  );
});

test("[C-01] context drawer never fabricates a 200k window when budget is unavailable and flags estimated windows", async () => {
  const { resolveBudgetWindowDisplay } = await loadTsModule(
    "src/features/context/contextLogic.ts",
    "contextLogicC01.mjs",
  );

  // Null budget -> unavailable (no fabricated 200,000 window)
  const missing = resolveBudgetWindowDisplay(null);
  assert.equal(missing.available, false);
  assert.equal(missing.windowTokens, null);
  assert.equal(missing.utilizationPct, null);

  // Zero-window budget -> unavailable
  const zeroWin = resolveBudgetWindowDisplay({
    totalContextTokens: 1200,
    contextWindow: 0,
    utilizationPct: 0,
    windowIsEstimated: false,
    reportedContextTokens: null,
    trailingEstimateTokens: 0,
  });
  assert.equal(zeroWin.available, false);
  assert.equal(zeroWin.windowTokens, null);

  // Real gateway window with estimated flag
  const estimated = resolveBudgetWindowDisplay({
    totalContextTokens: 50000,
    contextWindow: 128000,
    utilizationPct: 39.1,
    windowIsEstimated: true,
    reportedContextTokens: 49000,
    trailingEstimateTokens: 1000,
  });
  assert.equal(estimated.available, true);
  assert.equal(estimated.windowTokens, 128000);
  assert.equal(estimated.isEstimated, true);
  assert.equal(estimated.reportedTokens, 49000);
  assert.equal(estimated.trailingTokens, 1000);

  // Verify rendered TokenBudgetDrawer never fabricates a 200,000 window when budget is null
  const drawerMod = await loadTsModule(
    "src/features/context/TokenBudgetDrawer.tsx",
    "tokenBudgetDrawer-c01.mjs",
  );
  const drawerHtml = renderToStaticMarkup(
    React.createElement(drawerMod.TokenBudgetDrawer, {
      open: true,
      onClose: () => {},
      budget: null,
      activePath: [],
      onToggleMute: () => {},
      onCompactHistory: async () => {},
    }),
  );
  assert.doesNotMatch(
    drawerHtml,
    /200,000|200k/i,
    "TokenBudgetDrawer must never render a fabricated 200,000 context window when budget is null",
  );
});

test("[GOV-045] stored budget shows the system protocol as unmeasured; a run budget shows its compiled tokens", async () => {
  const { resolveBudgetWindowDisplay } = await loadTsModule(
    "src/features/context/contextLogic.ts",
    "contextLogicGov045.mjs",
  );
  const drawerMod = await loadTsModule(
    "src/features/context/TokenBudgetDrawer.tsx",
    "tokenBudgetDrawer-gov045.mjs",
  );
  const base = {
    globalRulesTokens: 13, skillTokens: 53, historyTokens: 356, mutedSavedTokens: 0,
    compactedSavedTokens: 0, activeCompactionsCount: 0, summaryTokens: 20, ragTokens: 0,
    storedOutputsCount: 0, contextWindow: 128000, windowIsEstimated: false,
    reportedContextTokens: null, trailingEstimateTokens: 0,
  };
  const stored = { ...base, systemProtocolTokens: 0, totalContextTokens: 442, utilizationPct: 0.35 };
  const compiled = { ...base, systemProtocolTokens: 1234, totalContextTokens: 1676, utilizationPct: 1.31 };
  assert.equal(resolveBudgetWindowDisplay(stored).systemProtocolMeasured, false);
  assert.equal(resolveBudgetWindowDisplay(compiled).systemProtocolMeasured, true);

  const render = (budget) =>
    renderToStaticMarkup(
      React.createElement(drawerMod.TokenBudgetDrawer, {
        open: true, onClose: () => {}, budget, activePath: [],
        onToggleMute: () => {}, onCompactHistory: async () => {},
      }),
    );
  const storedHtml = render(stored);
  assert.match(storedHtml, /Measured on next send/);
  assert.match(storedHtml, /Excludes the system protocol until the next message is sent/);
  assert.doesNotMatch(storedHtml, /System Protocol: 0 tok/);
  const compiledHtml = render(compiled);
  assert.match(compiledHtml, /System Protocol: 1\.2k tok|System Protocol: 1,234 tok/);
  assert.doesNotMatch(compiledHtml, /Measured on next send|Excludes the system protocol/);
  assert.match(compiledHtml, /Estimated: the gateway has not reported usage since the context last changed/);

  // CTX-ACCT-01: a gateway-reported total includes the system prompt and names its source.
  const reported = { ...stored, reportedContextTokens: 4020, trailingEstimateTokens: 12, totalContextTokens: 4032 };
  const reportedHtml = render(reported);
  assert.match(reportedHtml, /reported by the gateway for the last reply \+ 12 estimated since/);
  assert.doesNotMatch(reportedHtml, /Excludes the system protocol|Estimated: the gateway/);
});

test("[CTX-CACHE-01] the context drawer shows the last request's cached tokens and a refused cache key", async () => {
  const drawerMod = await loadTsModule(
    "src/features/context/TokenBudgetDrawer.tsx",
    "tokenBudgetDrawer-cache.mjs",
  );
  const base = {
    systemProtocolTokens: 0, globalRulesTokens: 13, skillTokens: 53, historyTokens: 356,
    mutedSavedTokens: 0, compactedSavedTokens: 0, activeCompactionsCount: 0, summaryTokens: 20,
    ragTokens: 0, storedOutputsCount: 0, contextWindow: 128000, windowIsEstimated: false,
    reportedContextTokens: 1510, trailingEstimateTokens: 0, totalContextTokens: 1510,
    utilizationPct: 1.18,
  };
  const render = (budget) =>
    renderToStaticMarkup(
      React.createElement(drawerMod.TokenBudgetDrawer, {
        open: true, onClose: () => {}, budget, activePath: [],
        onToggleMute: () => {}, onCompactHistory: async () => {},
      }),
    );
  const none = render({ ...base, lastRequestCache: null });
  assert.doesNotMatch(none, /Last request|prompt cache key/);
  const sent = render({
    ...base,
    lastRequestCache: { inputTokens: 1500, cachedTokens: 1152, cacheKey: "sent" },
  });
  assert.match(sent, /Last request: 1\.2k of 1\.5k input tokens read from the gateway cache|Last request: 1,152 of 1,500 input tokens read from the gateway cache/);
  assert.doesNotMatch(sent, /does not support a prompt cache key/);
  const refused = render({
    ...base,
    lastRequestCache: { inputTokens: 1500, cachedTokens: null, cacheKey: "rejected" },
  });
  assert.match(refused, /Last request: the gateway did not report cached tokens/);
  assert.match(refused, /The gateway does not support a prompt cache key; requests are sent without it/);
});

test("[C-05] context drawer summarizes per-level compaction savings and provides 1-click segment restore", async () => {
  const { summarizeCompactionSegments } = await loadTsModule(
    "src/features/context/contextLogic.ts",
    "contextLogicC05.mjs",
  );

  const summary = summarizeCompactionSegments([
    {
      id: "seg-1",
      conversationId: "c1",
      level: "summary",
      startMessageId: "m1",
      endMessageId: "m3",
      messageCount: 3,
      originalTokens: 40000,
      compactedTokens: 2000,
      savedTokens: 38000,
      summaryText: "Summary of the opening turns",
      restored: false,
      createdAt: "2026-12-01T00:00:00Z",
    },
    {
      id: "seg-2",
      conversationId: "c1",
      level: "summary",
      startMessageId: "m4",
      endMessageId: "m20",
      messageCount: 17,
      originalTokens: 120000,
      compactedTokens: 6000,
      savedTokens: 114000,
      summaryText: "Structured summary of architecture discussion",
      restored: false,
      createdAt: "2026-12-01T00:10:00Z",
    },
    {
      id: "seg-3",
      conversationId: "c1",
      level: "summary",
      startMessageId: "m21",
      endMessageId: "m30",
      messageCount: 10,
      originalTokens: 50000,
      compactedTokens: 3000,
      savedTokens: 47000,
      summaryText: "Previously restored segment",
      restored: true,
      createdAt: "2026-12-01T00:20:00Z",
    },
  ]);

  assert.equal(summary.activeSegmentsCount, 2);
  assert.equal(summary.restoredSegmentsCount, 1);
  assert.equal(summary.supersededSegmentsCount, 0);
  assert.equal(summary.totalSavedTokens, 152000);

  const transportMod = await loadTsModule(
    "src/core/transport/index.ts",
    "transport-c05.mjs",
  );
  assert.equal(typeof transportMod.ipc.restoreCompactedSegment, "function");
  assert.equal(typeof transportMod.ipc.listCompactionSegments, "function");
});

test("[CTX-SUM-01] a segment folded into a newer summary saves nothing on its own and shows as folded", async () => {
  const { summarizeCompactionSegments, compactionSegmentState } = await loadTsModule(
    "src/features/context/contextLogic.ts",
    "contextLogicSum01.mjs",
  );
  const segment = (id, savedTokens, restored = false) => ({
    id, conversationId: "c1", level: "summary", startMessageId: "m1", endMessageId: "m9",
    messageCount: 4, originalTokens: savedTokens + 100, compactedTokens: 100, savedTokens,
    summaryText: "## Goal", restored, createdAt: "2026-12-01T00:00:00Z",
  });
  const older = segment("seg-old", 1000);
  const newer = segment("seg-new", 3000);
  const summary = summarizeCompactionSegments([older, newer], ["seg-old"]);
  assert.equal(summary.activeSegmentsCount, 1);
  assert.equal(summary.supersededSegmentsCount, 1);
  assert.equal(summary.totalSavedTokens, 3000);
  assert.equal(compactionSegmentState(older, ["seg-old"]), "superseded");
  assert.equal(compactionSegmentState(newer, ["seg-old"]), "active");
  assert.equal(compactionSegmentState(segment("seg-r", 5, true), ["seg-r"]), "restored");
  // Once the newer one is restored the budget no longer lists the older one as folded.
  assert.equal(compactionSegmentState(older, []), "active");
});

test("[R-04] harness:attempt_reset rolls back only current attempt delta and preserves earlier turns", async () => {
  const { createAttemptRollbackTracker } = await loadTsModule(
    "src/app/attemptRollback.ts",
    "attemptRollback.mjs",
  );

  const tracker = createAttemptRollbackTracker();

  // Turn 1 Attempt 1 streams partial text then drops -> Attempt 2 reset clears Turn 1 partial text
  const turn1Reset = tracker.applyAttemptReset({
    messageId: "m-1",
    turn: 1,
    attempt: 2,
    currentContent: "Half-broken turn 1",
    currentReasoning: "partial thought",
  });
  assert.equal(turn1Reset.content, "");
  assert.equal(turn1Reset.reasoning, "");

  // Turn 1 Attempt 2 succeeds and finishes before entering executing_tool -> checkpoint committed!
  tracker.checkpointCommitted("m-1", 1, "Turn 1 completed.\n", "Turn 1 thought.");

  // Turn 2 Attempt 1 streams partial text after Turn 1, then drops -> Attempt 2 reset MUST keep Turn 1!
  const turn2Reset = tracker.applyAttemptReset({
    messageId: "m-1",
    turn: 2,
    attempt: 2,
    currentContent: "Turn 1 completed.\nBroken turn 2 chunk",
    currentReasoning: "Turn 1 thought.Broken thought 2",
  });
  assert.equal(turn2Reset.content, "Turn 1 completed.\n");
  assert.equal(turn2Reset.reasoning, "Turn 1 thought.");

  // Cleanup after run finishes
  tracker.clear("m-1");
});

test("[6.2] unified Ask card formats kind, whyAsked, ruleLayer/ruleId, fingerprint/snippet, merged items, and decision policy", async () => {
  const { buildAskCardViewModel } = await loadTsModule(
    "src/features/ask/askModel.ts",
    "askModel.mjs",
  );

  // 1. Trust SSH Host request -> shows fingerprint, NEVER allows approve_for_run
  const hostReq = {
    requestId: "req-host-1",
    conversationId: "c1",
    spaceId: null,
    kind: "trust_host",
    category: "high_risk_ssh",
    summary: "Verify host key for prod-web",
    whyAsked: "First connection to an unknown SSH host key",
    ruleId: "ssh-trust-host",
    ruleLayer: "fixed",
    matchedSnippet: "SHA256:abc123def456xyz789",
    mergedItems: [],
    targetUrl: null,
    actionsPreview: ["ssh prod-web (ed25519)"],
    createdAt: "2026-12-01T00:00:00Z",
  };
  const hostVm = buildAskCardViewModel(hostReq);
  assert.equal(hostVm.kindKey, "ask.kind.trust_host");
  assert.equal(hostVm.layerKey, "ask.layer.fixed");
  assert.equal(hostVm.isFingerprint, true);
  assert.equal(hostVm.allowApproveForRun, false);
  assert.equal(hostVm.ruleId, "ssh-trust-host");
  assert.equal(hostVm.matchedSnippet, "SHA256:abc123def456xyz789");

  // 2. Non-fixed default rule with merged items -> allows approve_for_run
  const guardReq = {
    requestId: "req-guard-2",
    conversationId: "c1",
    spaceId: null,
    kind: "guard_action",
    category: "external_submit",
    summary: "Submit deployment form",
    whyAsked: "Action submits data to an external site",
    ruleId: "def-external-submit",
    ruleLayer: "default",
    matchedSnippet: "POST https://deploy.example.com/release",
    mergedItems: ["Click Submit button", "Confirm release tag v2.1"],
    targetUrl: "https://deploy.example.com/release",
    actionsPreview: ["click #submit"],
    createdAt: "2026-12-01T00:01:00Z",
  };
  const guardVm = buildAskCardViewModel(guardReq);
  assert.equal(guardVm.kindKey, "ask.kind.guard_action");
  assert.equal(guardVm.layerKey, "ask.layer.default");
  assert.equal(guardVm.isFingerprint, false);
  assert.equal(guardVm.allowApproveForRun, true);
  assert.equal(guardVm.mergedItems.length, 2);

  // Verify rendered AskBanner displays summary, whyAsked, and approve actions for guardReq
  const bannerHarness = await bundleHarness(
    outDir,
    "ask-banner-cva",
    [
      `export { AskBanner } from "@/features/ask/AskBanner";`,
      `export { I18nProvider, createTranslator } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );
  const bannerHtml = renderToStaticMarkup(
    React.createElement(
      bannerHarness.I18nProvider,
      null,
      React.createElement(bannerHarness.AskBanner, {
        approvals: [guardReq],
        onResolve: () => {},
      }),
    ),
  );
  assert.ok(bannerHtml.includes("Submit deployment form"));
  assert.ok(bannerHtml.includes("Action submits data to an external site"));
  const tEn = bannerHarness.createTranslator("en");
  assert.ok(bannerHtml.includes(tEn("ask.approveOnce")));
  assert.ok(bannerHtml.includes(tEn("ask.approveForRun")));
});

test("[R-13] OpenSSH UI formats ~/.ssh/config aliases, parses typed destinations and labels every host state", async () => {
  const { formatSshAliasOption, getSshStatePresentation, parseSshDestination } =
    await loadTsModule("src/features/ssh/sshLogic.ts", "sshLogic.mjs");

  assert.equal(
    formatSshAliasOption({ alias: "prod-web", hostName: "10.0.0.12", user: "deploy", port: 2222 }),
    "prod-web (deploy@10.0.0.12:2222)",
  );
  assert.equal(
    formatSshAliasOption({ alias: "bastion", hostName: "bastion.internal", user: null, port: 22 }),
    "bastion (bastion.internal)",
  );

  // What the user types in "Connect remote server" becomes the destination OpenSSH receives.
  assert.deepEqual(parseSshDestination(" prod-web "), { ok: true, alias: "prod-web" });
  assert.deepEqual(parseSshDestination("deploy@10.0.0.12"), { ok: true, alias: "deploy@10.0.0.12" });
  assert.deepEqual(parseSshDestination("deploy@10.0.0.12:2222"), { ok: true, alias: "ssh://deploy@10.0.0.12:2222" });
  assert.deepEqual(parseSshDestination("[::1]:2222"), { ok: true, alias: "ssh://[::1]:2222" });
  assert.deepEqual(parseSshDestination("ssh://host:22"), { ok: true, alias: "ssh://host:22" });
  assert.deepEqual(parseSshDestination(""), { ok: false, reason: "empty" });
  assert.deepEqual(parseSshDestination("a b"), { ok: false, reason: "spaces" });
  assert.deepEqual(parseSshDestination("host:99999"), { ok: false, reason: "port" });
  assert.deepEqual(parseSshDestination("host:abc"), { ok: false, reason: "port" });

  // Honest state mapping: direct_available is "Available" (NOT "Read-Only") with no fake Disconnect
  const direct = getSshStatePresentation("direct_available");
  assert.equal(direct.labelKey, "ssh.status.directAvailable");
  assert.equal(direct.isDirectAvailable, true);
  assert.equal(direct.showDisconnectButton, false);
  assert.equal(getSshStatePresentation("connected").showDisconnectButton, true);
  assert.equal(getSshStatePresentation("connected").showConnectButton, false);
  assert.equal(getSshStatePresentation("disconnected").showConnectButton, true);

  // SSH-01: offline, reconnecting, failed and stopped are four distinct labels in every language.
  const stateHarness = await bundleHarness(
    outDir,
    "ssh-state-labels",
    [`export { createTranslator } from "@/core/i18n";`],
    { liveZustand: true },
  );
  const fourStates = ["disconnected", "reconnecting", "failed", "stopped"].map(
    (state) => getSshStatePresentation(state).labelKey,
  );
  assert.equal(new Set(fourStates).size, 4, `labels: ${fourStates}`);
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = stateHarness.createTranslator(locale);
    const shown = fourStates.map((key) => t(key));
    assert.equal(new Set(shown).size, 4, `${locale}: ${shown}`);
    assert.ok(shown.every((text, i) => text && text !== fourStates[i]), `${locale} missing: ${shown}`);
  }
  assert.equal(getSshStatePresentation("stopped").showConnectButton, true);
  assert.equal(getSshStatePresentation("failed").showConnectButton, true);
});

test("[Stage4-i18n & Gates] Stage 4 keys are merged into en/zh-CN/zh-TW with full parity, stage4Keys.ts is removed, and all 8 ENFORCED checks pass", async () => {
  assert.equal(
    existsSync(path.join(rootDir, "src/core/i18n/stage4Keys.ts")),
    false,
    "Temporary stage4Keys.ts must be deleted after Beat 4C merge",
  );

  const { en } = await loadTsModule("src/core/i18n/en.ts", "i18n-en.mjs");
  const { zhCN } = await loadTsModule("src/core/i18n/zh-CN.ts", "i18n-zhcn.mjs");
  const { zhTW } = await loadTsModule("src/core/i18n/zh-TW.ts", "i18n-zhtw.mjs");

  const enKeys = Object.keys(en).sort();
  assert.deepEqual(Object.keys(zhCN).sort(), enKeys);
  assert.deepEqual(Object.keys(zhTW).sort(), enKeys);

  assert.equal(
    zhCN["ssh.cancelledRemoteNotice"],
    "已停止等待，远端命令可能仍在运行。",
  );
  assert.equal(
    en["budget.compactionSegments"],
    "Compacted Segments ({count})",
  );
  assert.ok(en["budget.compactedToast"]);
  assert.ok(zhCN["budget.compactedToast"]);
  assert.ok(zhTW["budget.compactedToast"]);

  const { runAllChecks } = await import("../scripts/check.mjs");
  const report = await runAllChecks(rootDir);
  assert.equal(report.totalErrors, 0, "All ENFORCED gates must have 0 errors");
  assert.equal(report.totalWarnings, 0, "All ENFORCED gates must have 0 warnings");
});

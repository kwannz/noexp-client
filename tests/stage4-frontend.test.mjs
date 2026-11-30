import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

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
  return import(`${path.join(outDir, outFileName)}?t=${Date.now()}-${Math.random()}`);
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

  // 5. Verify ChatStream uses computeVirtualWindow and React.memo on ChatMessageItem & MarkdownMessage
  const streamSrc = await readFile(
    path.join(rootDir, "src/features/chat/ChatStream.tsx"),
    "utf8",
  );
  const itemSrc = await readFile(
    path.join(rootDir, "src/features/chat/ChatMessageItem.tsx"),
    "utf8",
  );
  const mdSrc = await readFile(
    path.join(rootDir, "src/features/chat/MarkdownMessage.tsx"),
    "utf8",
  );
  assert.match(streamSrc, /computeVirtualWindow\s*\(/);
  assert.match(itemSrc, /memo\s*\(/);
  assert.match(mdSrc, /memo\s*\(/);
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
    calibrationFactor: 1.0,
  });
  assert.equal(zeroWin.available, false);
  assert.equal(zeroWin.windowTokens, null);

  // Real gateway window with estimated flag
  const estimated = resolveBudgetWindowDisplay({
    totalContextTokens: 50000,
    contextWindow: 128000,
    utilizationPct: 39.1,
    windowIsEstimated: true,
    calibrationFactor: 1.12,
  });
  assert.equal(estimated.available, true);
  assert.equal(estimated.windowTokens, 128000);
  assert.equal(estimated.isEstimated, true);
  assert.equal(estimated.calibrationLabel, "1.12");

  // Verify TokenBudgetDrawer removes hardcoded 200000 fallback
  const drawerSrc = await readFile(
    path.join(rootDir, "src/features/context/TokenBudgetDrawer.tsx"),
    "utf8",
  );
  assert.doesNotMatch(
    drawerSrc,
    /contextWindow\s*\?\?\s*200000/,
    "TokenBudgetDrawer must never hardcode a 200,000 context window fallback",
  );
  assert.match(drawerSrc, /resolveBudgetWindowDisplay\s*\(/);
  assert.match(drawerSrc, /windowIsEstimated|budgetDisplay\.isEstimated/);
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
      level: "tool_output_trim",
      startMessageId: "m1",
      endMessageId: "m3",
      messageCount: 3,
      originalTokens: 40000,
      compactedTokens: 2000,
      savedTokens: 38000,
      summaryText: "Cleared 3 old tool outputs",
      restored: false,
      createdAt: "2026-12-01T00:00:00Z",
    },
    {
      id: "seg-2",
      conversationId: "c1",
      level: "segment_summary",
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
      level: "deep_summary",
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
  assert.equal(summary.totalSavedTokens, 152000);
  assert.equal(summary.savedByLevel.tool_output_trim, 38000);
  assert.equal(summary.savedByLevel.segment_summary, 114000);
  assert.equal(summary.savedByLevel.deep_summary, 0);

  const drawerSrc = await readFile(
    path.join(rootDir, "src/features/context/TokenBudgetDrawer.tsx"),
    "utf8",
  );
  const actionsSrc = await readFile(
    path.join(rootDir, "src/app/useWorkspaceActions.ts"),
    "utf8",
  );
  assert.match(drawerSrc, /summarizeCompactionSegments\s*\(/);
  assert.match(drawerSrc, /onRestoreCompactedSegment/);
  assert.match(drawerSrc, /budget\.compactionRestore/);
  assert.match(actionsSrc, /ipc\.restoreCompactedSegment/);
  assert.match(actionsSrc, /ipc\.listCompactionSegments/);
});

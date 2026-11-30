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

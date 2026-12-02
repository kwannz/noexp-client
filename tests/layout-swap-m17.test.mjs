import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";

const outDir = path.resolve(".test-cache-layout-swap-m17");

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

function createMemoryStorage() {
  const map = new Map();
  return {
    getItem(key) {
      return map.has(key) ? map.get(key) : null;
    },
    setItem(key, value) {
      map.set(String(key), String(value));
    },
    removeItem(key) {
      map.delete(String(key));
    },
    clear() {
      map.clear();
    },
    dump() {
      return Object.fromEntries(map.entries());
    },
  };
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[6.6 M17] viewport tier resolution and narrow-tier swap gating", async () => {
  const { resolveViewportTier, canSwapPanels } = await loadTsModule(
    "src/core/layoutModel.ts",
    "layoutModelTier.mjs",
  );

  assert.equal(resolveViewportTier(1920), "wide");
  assert.equal(resolveViewportTier(1440), "wide");
  assert.equal(resolveViewportTier(1439), "medium");
  assert.equal(resolveViewportTier(1280), "medium");
  assert.equal(resolveViewportTier(1024), "medium");
  assert.equal(resolveViewportTier(1023), "narrow");
  assert.equal(resolveViewportTier(390), "narrow");

  assert.equal(canSwapPanels("wide"), true);
  assert.equal(canSwapPanels("medium"), true);
  assert.equal(canSwapPanels("narrow"), false);
});

test("[6.6 M17] swap() exchanges placement AND regions[0].width <-> regions[1].width", async () => {
  const {
    createDefaultLayout,
    swapLayoutPanels,
    flipSidebarSide,
    resizeRegionsFromPointer,
    shouldSwapOnHeaderDrop,
  } = await loadTsModule("src/core/layoutModel.ts", "layoutModelSwap.mjs");

  const initial = createDefaultLayout("wide");
  assert.deepEqual(initial.placement, { chat: "a", workspace: "b" });
  assert.equal(initial.regions[0].id, "a");
  assert.equal(initial.regions[1].id, "b");
  assert.equal(initial.regions[0].width + initial.regions[1].width, 100);

  // Resize to asymmetric split 65 / 35
  const resized = resizeRegionsFromPointer(initial, 100, 1000, 750);
  assert.equal(resized.regions[0].width, 65);
  assert.equal(resized.regions[1].width, 35);

  // Swap exchanges placement AND region widths
  const swapped = swapLayoutPanels(resized);
  assert.deepEqual(swapped.placement, { chat: "b", workspace: "a" });
  assert.equal(swapped.regions[0].id, "a");
  assert.equal(swapped.regions[1].id, "b");
  assert.equal(swapped.regions[0].width, 35);
  assert.equal(swapped.regions[1].width, 65);

  // Double swap restores original placement & widths
  const swappedBack = swapLayoutPanels(swapped);
  assert.deepEqual(swappedBack.placement, { chat: "a", workspace: "b" });
  assert.equal(swappedBack.regions[0].width, 65);
  assert.equal(swappedBack.regions[1].width, 35);

  // Sidebar flip
  const rightSidebar = flipSidebarSide(initial);
  assert.equal(rightSidebar.sidebar.side, "right");
  assert.equal(flipSidebarSide(rightSidebar).sidebar.side, "left");

  // Header drag midline crossing detection
  assert.equal(shouldSwapOnHeaderDrop("a", 0, 1000, 620), true);
  assert.equal(shouldSwapOnHeaderDrop("a", 0, 1000, 380), false);
  assert.equal(shouldSwapOnHeaderDrop("b", 0, 1000, 400), true);
  assert.equal(shouldSwapOnHeaderDrop("b", 0, 1000, 600), false);
});

test("[6.6 M17] corrupted or unknown localStorage JSON falls back to default and logs warning", async () => {
  const { parseStoredLayout, createDefaultLayout } = await loadTsModule(
    "src/core/layoutModel.ts",
    "layoutModelParse.mjs",
  );

  const cases = [
    "{broken json",
    "null",
    "[]",
    JSON.stringify({ unknown: true }),
    JSON.stringify({
      sidebar: { side: "top", width: 260, open: true },
      regions: [{ id: "a", width: 50 }, { id: "b", width: 50 }],
      placement: { chat: "a", workspace: "b" },
    }),
    JSON.stringify({
      sidebar: { side: "left", width: 260, open: true },
      regions: [{ id: "a", width: 50 }, { id: "b", width: 50 }],
      placement: { chat: "a", workspace: "a" },
    }),
    JSON.stringify({
      sidebar: { side: "left", width: 260, open: true },
      regions: [{ id: "a", width: -5 }, { id: "b", width: 0 }],
      placement: { chat: "a", workspace: "b" },
    }),
  ];

  const expectedDefault = createDefaultLayout("medium");
  for (const raw of cases) {
    const warnings = [];
    const parsed = parseStoredLayout(raw, "medium", (msg) => warnings.push(msg));
    assert.deepEqual(parsed, expectedDefault, `Corrupted payload must recover to default: ${raw}`);
    assert.ok(warnings.length > 0, `Corrupted payload must log a warning: ${raw}`);
  }
});

test("[6.6 M17] layoutStore persists separately by wide/medium tier and handles narrow fallback", async () => {
  const mem = createMemoryStorage();
  globalThis.localStorage = mem;

  const { useLayoutStore } = await loadTsModule(
    "src/core/layoutStore.ts",
    "layoutStoreM17.mjs",
  );
  const { layoutStorageKey } = await loadTsModule(
    "src/core/layoutModel.ts",
    "layoutModelKey.mjs",
  );

  // Wide tier: resize + swap + sidebar flip
  useLayoutStore.getState().setViewportWidth(1600);
  useLayoutStore.getState().resetLayout();
  useLayoutStore.getState().setRegionWidths(64, 36);
  useLayoutStore.getState().swapPanels();
  useLayoutStore.getState().flipSidebarSide();

  const wideState = useLayoutStore.getState();
  assert.equal(wideState.viewportTier, "wide");
  assert.deepEqual(wideState.layout.placement, { chat: "b", workspace: "a" });
  assert.equal(wideState.layout.regions[0].width, 36);
  assert.equal(wideState.layout.regions[1].width, 64);
  assert.equal(wideState.layout.sidebar.side, "right");
  assert.ok(mem.getItem(layoutStorageKey("wide")), "Wide layout must be persisted");

  // Switching to medium tier loads medium's independent default without overwriting wide
  useLayoutStore.getState().setViewportWidth(1280);
  const medState = useLayoutStore.getState();
  assert.equal(medState.viewportTier, "medium");
  assert.deepEqual(medState.layout.placement, { chat: "a", workspace: "b" });
  assert.equal(medState.layout.sidebar.side, "left");

  // Narrow tier disables swapPanels (no-op) and switches narrowActivePane cleanly
  useLayoutStore.getState().setViewportWidth(800);
  assert.equal(useLayoutStore.getState().viewportTier, "narrow");
  useLayoutStore.getState().swapPanels();
  assert.deepEqual(useLayoutStore.getState().layout.placement, { chat: "a", workspace: "b" });
  useLayoutStore.getState().setNarrowActivePane("workspace");
  assert.equal(useLayoutStore.getState().narrowActivePane, "workspace");

  // Returning to wide tier restores the exact persisted wide layout
  useLayoutStore.getState().setViewportWidth(1600);
  const restoredWide = useLayoutStore.getState();
  assert.equal(restoredWide.viewportTier, "wide");
  assert.deepEqual(restoredWide.layout.placement, { chat: "b", workspace: "a" });
  assert.equal(restoredWide.layout.regions[0].width, 36);
  assert.equal(restoredWide.layout.sidebar.side, "right");

  delete globalThis.localStorage;
});

test("[6.6 M17] keyboard shortcut matcher recognizes Cmd/Ctrl+Shift+\\ without colliding with Cmd+\\", async () => {
  const { isPanelSwapShortcut } = await loadTsModule(
    "src/app/useGlobalShortcuts.ts",
    "shortcutsM17.mjs",
  );

  assert.equal(
    isPanelSwapShortcut({ metaKey: true, ctrlKey: false, shiftKey: true, key: "|", code: "Backslash" }),
    true,
  );
  assert.equal(
    isPanelSwapShortcut({ metaKey: false, ctrlKey: true, shiftKey: true, key: "\\", code: "Backslash" }),
    true,
  );
  assert.equal(
    isPanelSwapShortcut({ metaKey: true, ctrlKey: false, shiftKey: false, key: "\\", code: "Backslash" }),
    false,
  );
  assert.equal(
    isPanelSwapShortcut({ metaKey: false, ctrlKey: false, shiftKey: true, key: "|", code: "Backslash" }),
    false,
  );
});

test("[6.5 R7] computeUsageMeterMetrics preserves null when gateway omits usage and marks 60%/80% thresholds", async () => {
  const { computeUsageMeterMetrics } = await loadTsModule(
    "src/features/chat/usageMetrics.ts",
    "usageMetricsR7.mjs",
  );

  const empty = computeUsageMeterMetrics(null);
  assert.equal(empty.ratioPct, null);
  assert.equal(empty.tone, "unknown");
  assert.equal(empty.fillPct, 0);

  const nullGateway = computeUsageMeterMetrics({
    runId: "r1",
    conversationId: "c1",
    messageId: "m1",
    turn: 1,
    inputTokens: null,
    outputTokens: null,
    contextTokens: null,
    contextWindow: 128000,
    conversationInputTokens: null,
    conversationOutputTokens: null,
    seq: 1,
  });
  assert.equal(nullGateway.ratioPct, null);
  assert.equal(nullGateway.tone, "unknown");
  assert.equal(nullGateway.conversationInputTokens, null);

  const normal = computeUsageMeterMetrics({
    runId: "r2",
    conversationId: "c1",
    messageId: "m2",
    turn: 1,
    inputTokens: 40000,
    outputTokens: 500,
    contextTokens: 40000,
    contextWindow: 100000,
    conversationInputTokens: 40000,
    conversationOutputTokens: 500,
    seq: 2,
  });
  assert.equal(normal.ratioPct, 40);
  assert.equal(normal.tone, "normal");

  const warn = computeUsageMeterMetrics({
    runId: "r3",
    conversationId: "c1",
    messageId: "m3",
    turn: 2,
    inputTokens: 65000,
    outputTokens: 500,
    contextTokens: 65000,
    contextWindow: 100000,
    conversationInputTokens: 105000,
    conversationOutputTokens: 1000,
    seq: 3,
  });
  assert.equal(warn.ratioPct, 65);
  assert.equal(warn.tone, "warn");

  const critical = computeUsageMeterMetrics({
    runId: "r4",
    conversationId: "c1",
    messageId: "m4",
    turn: 3,
    inputTokens: 85000,
    outputTokens: 500,
    contextTokens: 85000,
    contextWindow: 100000,
    conversationInputTokens: 190000,
    conversationOutputTokens: 1500,
    seq: 4,
  });
  assert.equal(critical.ratioPct, 85);
  assert.equal(critical.tone, "critical");
});

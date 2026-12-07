import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import { bundleAndImport } from "./helpers/ssr.mjs";

const outDir = path.resolve(".test-cache-layout-store-single-owner");

async function loadTsModule(entryRelPath, outFileName) {
  return bundleAndImport(outDir, entryRelPath, outFileName);
}

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

test("[2.4] useLayoutStore enforces mutually-exclusive activeDrawer & modelPaletteOpen", async () => {
  const { useLayoutStore } = await loadTsModule(
    "src/core/layoutStore.ts",
    "layoutStore.mjs",
  );

  useLayoutStore.getState().closeAllOverlays();
  assert.equal(useLayoutStore.getState().activeDrawer, null);
  assert.equal(useLayoutStore.getState().modelPaletteOpen, false);

  useLayoutStore.getState().openDrawer("feedback");
  assert.equal(useLayoutStore.getState().activeDrawer, "feedback");

  // Switching drawers replaces the active drawer cleanly (never two open at once)
  useLayoutStore.getState().openDrawer("tasks");
  assert.equal(useLayoutStore.getState().activeDrawer, "tasks");

  // Closing the active overlay uses the shared close operation.
  useLayoutStore.getState().closeDrawer();
  assert.equal(useLayoutStore.getState().activeDrawer, null);

  // Opening model palette closes any active drawer and vice versa
  useLayoutStore.getState().openDrawer("settings");
  useLayoutStore.getState().setModelPaletteOpen(true);
  assert.equal(useLayoutStore.getState().modelPaletteOpen, true);
  assert.equal(useLayoutStore.getState().activeDrawer, null);

  useLayoutStore.getState().openDrawer("memory");
  assert.equal(useLayoutStore.getState().activeDrawer, "memory");
  assert.equal(useLayoutStore.getState().modelPaletteOpen, false);

  useLayoutStore.getState().closeAllOverlays();
  assert.equal(useLayoutStore.getState().activeDrawer, null);
  assert.equal(useLayoutStore.getState().modelPaletteOpen, false);
});

test("[UI-ERG-05] opening the split workspace via setSplitOpen collapses the sidebar below 1240px and keeps it at 1440px", async () => {
  const { useLayoutStore } = await loadTsModule(
    "src/core/layoutStore.ts",
    "layoutStore-ui-erg-05.mjs",
  );
  const store = useLayoutStore.getState();
  store.setViewportWidth(1440);
  store.setSidebarOpen(true);
  store.setSplitOpen(false);
  store.setSplitOpen(true);
  assert.equal(useLayoutStore.getState().layout.sidebar.open, true, "sidebar stays open at 1440px");

  store.setSplitOpen(false);
  store.setViewportWidth(1180);
  store.setSidebarOpen(true);
  assert.equal(useLayoutStore.getState().layout.sidebar.open, true);
  store.setSplitOpen(true);
  assert.equal(
    useLayoutStore.getState().layout.sidebar.open,
    false,
    "opening the split pane at 1180px collapses the sidebar automatically",
  );
  store.setSplitOpen(false);
});

test("[2.4] feature stores do not hold duplicate open/drawerOpen booleans", async () => {
  const storePaths = [
    ["src/features/diagnostics/store.ts", "useDiagnosticsStore", "diagStore.mjs"],
    ["src/features/feedback/store.ts", "useFeedbackStore", "fbStore.mjs"],
    ["src/features/monitor/store.ts", "useMonitorStore", "monStore.mjs"],
    ["src/features/skills/store.ts", "useSkillsStore", "skillsStore.mjs"],
    ["src/features/schedules/store.ts", "useSchedulesStore", "schedStore.mjs"],
    ["src/features/tasks/store.ts", "useTasksStore", "tasksStore.mjs"],
    ["src/features/workspace/store.ts", "useWorkspaceStore", "wsStore.mjs"],
  ];

  for (const [relPath, exportName, outFile] of storePaths) {
    const mod = await loadTsModule(relPath, outFile);
    const state = mod[exportName].getState();
    assert.equal(
      "open" in state,
      false,
      `${relPath} must not own a duplicate 'open' boolean`,
    );
    assert.equal(
      "drawerOpen" in state,
      false,
      `${relPath} must not own a duplicate 'drawerOpen' boolean`,
    );
  }
});

test("[2.4] getActiveRunIdForConversation reads directly from useRunStore without ref copies", async () => {
  const { useRunStore, getActiveRunIdForConversation } = await loadTsModule(
    "src/core/runStore.ts",
    "runStore24.mjs",
  );

  useRunStore.getState().resetAll();
  assert.equal(getActiveRunIdForConversation("conv-1"), null);

  useRunStore.getState().onSendResponse({
    runId: "run-42",
    conversationId: "conv-1",
    assistantMessageId: "msg-1",
  });
  assert.equal(getActiveRunIdForConversation("conv-1"), "run-42");
  assert.equal(getActiveRunIdForConversation("conv-2"), null);

  useRunStore.getState().onDoneEvent({
    runId: "run-42",
    conversationId: "conv-1",
    messageId: "msg-1",
    seq: 1,
    terminal: true,
    content: "ok",
    reasoning: null,
    usage: null,
  });
  assert.equal(getActiveRunIdForConversation("conv-1"), null);
});

test("[2.7] feedback, Settings Developer and the sidebar side share the single layout store", async () => {
  const { useLayoutStore } = await loadTsModule(
    "src/core/layoutStore.ts",
    "layoutStore27.mjs",
  );

  useLayoutStore.getState().closeAllOverlays();
  useLayoutStore.getState().openDrawer("feedback");
  assert.equal(useLayoutStore.getState().activeDrawer, "feedback");

  useLayoutStore.getState().openSettingsSection("developer", "monitor");
  assert.equal(useLayoutStore.getState().activeDrawer, "settings");
  assert.equal(useLayoutStore.getState().settingsSection, "developer");
  assert.equal(useLayoutStore.getState().diagnosticsTab, "monitor");

  useLayoutStore.getState().setSidebarSide("right");
  assert.equal(useLayoutStore.getState().layout.sidebar.side, "right");
  useLayoutStore.getState().setSidebarSide("left");
  assert.equal(useLayoutStore.getState().layout.sidebar.side, "left");

  useLayoutStore.getState().openTasksTab("workflows");
  assert.equal(useLayoutStore.getState().activeDrawer, "tasks");
  assert.equal(useLayoutStore.getState().tasksTab, "workflows");

  useLayoutStore.getState().openTasksTab("schedules");
  assert.equal(useLayoutStore.getState().activeDrawer, "tasks");
  assert.equal(useLayoutStore.getState().tasksTab, "schedules");

  useLayoutStore.getState().closeAllOverlays();
  assert.equal(useLayoutStore.getState().activeDrawer, null);
});

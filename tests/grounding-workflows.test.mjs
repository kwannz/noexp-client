import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";
import { runAllChecks } from "../scripts/check.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const outDir = scratchDir("round3-p2-ui");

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

test("[R3-2A-1] Background task active/recent partitioning, upsert sorting, and duration formatting across all 7 kinds", async () => {
  const wfMod = await loadTsModule(
    "src/features/workflows/store.ts",
    "workflowStore.mjs",
  );

  // Active vs Recent status classification
  for (const active of ["queued", "running", "awaiting_approval"]) {
    assert.equal(wfMod.isBackgroundJobActive(active), true, `${active} must be active`);
  }
  for (const recent of ["completed", "cancelled", "failed"]) {
    assert.equal(wfMod.isBackgroundJobActive(recent), false, `${recent} must be recent`);
  }

  const base = {
    conversationId: "conv-1",
    runId: "run-1",
    progressPct: null,
    stage: null,
    logSummary: "ok",
    startedAt: "2026-12-01T09:00:00Z",
    updatedAt: "2026-12-01T09:00:10Z",
    cancellable: true,
  };

  let tasks = [];
  tasks = wfMod.upsertBackgroundJob(tasks, {
    ...base,
    taskId: "t-done",
    kind: "terminal",
    title: "cargo test",
    status: "completed",
    updatedAt: "2026-12-01T09:05:00Z",
    cancellable: false,
  });
  tasks = wfMod.upsertBackgroundJob(tasks, {
    ...base,
    taskId: "t-run",
    kind: "agent_run",
    title: "Refactor guard",
    status: "running",
    updatedAt: "2026-12-01T09:02:00Z",
  });
  tasks = wfMod.upsertBackgroundJob(tasks, {
    ...base,
    taskId: "t-wait",
    kind: "workflow",
    title: "Plan approval",
    status: "awaiting_approval",
    updatedAt: "2026-12-01T09:03:00Z",
  });

  // Active tasks sort before recent tasks regardless of timestamp
  assert.deepEqual(
    tasks.map((t) => t.taskId),
    ["t-wait", "t-run", "t-done"],
  );

  // Upsert replaces existing taskId cleanly when transitioning to completed
  tasks = wfMod.upsertBackgroundJob(tasks, {
    ...base,
    taskId: "t-run",
    kind: "agent_run",
    title: "Refactor guard",
    status: "completed",
    updatedAt: "2026-12-01T09:06:00Z",
    cancellable: false,
  });
  const parted = wfMod.partitionBackgroundJobs(tasks);
  assert.deepEqual(
    parted.active.map((t) => t.taskId),
    ["t-wait"],
  );
  assert.deepEqual(
    parted.recent.map((t) => t.taskId),
    ["t-run", "t-done"],
  );

  assert.equal(
    wfMod.formatBackgroundJobDuration(
      "2026-12-01T09:00:00Z",
      "2026-12-01T09:00:45Z",
      undefined,
      false,
    ),
    "45s",
  );
  assert.equal(
    wfMod.formatBackgroundJobDuration(
      "2026-12-01T09:00:00Z",
      "2026-12-01T09:02:15Z",
      undefined,
      false,
    ),
    "2m 15s",
  );
});

test("[R3-2A-2] Plan-First workflow stages, step creation, and Drawer/Pill/Card wiring + IME guards", async () => {
  const wfMod = await loadTsModule(
    "src/features/workflows/store.ts",
    "workflowStore-steps.mjs",
  );

  assert.deepEqual(wfMod.WORKFLOW_PROGRESS_STAGES, [
    "plan",
    "awaiting_approval",
    "execute",
    "verify",
    "completed",
  ]);
  assert.equal(wfMod.getWorkflowStageIndex("plan"), 0);
  assert.equal(wfMod.getWorkflowStageIndex("execute"), 2);
  assert.equal(wfMod.getWorkflowStageIndex("dispatched"), 2, "a started plan stays in the Execute step");
  assert.equal(wfMod.getWorkflowStageIndex("cancelled"), -1);

  assert.equal(wfMod.createWorkflowStep("   "), null);
  const step = wfMod.createWorkflowStep("Add unit tests", "cargo test -p core");
  assert.ok(step && step.id.startsWith("step-"));
  assert.equal(step.title, "Add unit tests");
  assert.equal(step.done, false);
  assert.equal(step.verifyCmd, "cargo test -p core");

  const empty = wfMod.createEmptyWorkflowState("conv-42");
  assert.equal(empty.conversationId, "conv-42");
  assert.equal(empty.stage, "plan");
  assert.deepEqual(empty.groundingWarnings, []);

  // Reopening a completed/cancelled workflow resets stage to `plan`
  const reopenedFromDone = wfMod.buildWorkflowPlanPayload(
    { ...empty, stage: "completed" },
    "conv-42",
    "Next iteration",
    [step],
  );
  assert.equal(reopenedFromDone.stage, "plan");
  assert.equal(reopenedFromDone.summary, "Next iteration");
  assert.equal(reopenedFromDone.steps.length, 1);

  const reopenedFromCancelled = wfMod.buildWorkflowPlanPayload(
    { ...empty, stage: "cancelled" },
    "conv-42",
    "Retry plan",
    [],
  );
  assert.equal(reopenedFromCancelled.stage, "plan");

  // Unsaved draft detection prevents losing edits on advance
  assert.equal(wfMod.isWorkflowDraftDirty(null, "", []), false);
  assert.equal(wfMod.isWorkflowDraftDirty(null, "Draft plan", []), true);
  assert.equal(
    wfMod.isWorkflowDraftDirty(
      { ...empty, summary: "Old", steps: [step] },
      "Old",
      [{ ...step, verifyCmd: "cargo test -p app" }],
    ),
    true,
  );
  assert.equal(
    wfMod.isWorkflowDraftDirty(
      { ...empty, summary: "Old", steps: [step] },
      "Old",
      [step],
    ),
    false,
  );

  const wfHarness = await bundleHarness(
    outDir,
    "workflows-render-harness",
    [
      `export { useWorkflowStore } from "@/features/workflows/store";`,
      `export { BackgroundTasksPill } from "@/features/workflows/BackgroundTasksPill";`,
      `export { PlanApprovalCard } from "@/features/workflows/PlanApprovalCard";`,
      `export { WorkflowDrawer } from "@/features/workflows/WorkflowDrawer";`,
      `export { ipc } from "@/core/transport";`,
      `export { I18nProvider } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );

  for (const method of [
    "listBackgroundTasks",
    "cancelBackgroundTask",
    "getWorkflowState",
    "saveWorkflowPlan",
    "approveWorkflowPlan",
    "advanceWorkflowStage",
    "listen",
  ]) {
    assert.equal(
      typeof wfHarness.ipc[method],
      "function",
      `transport ipc must expose ${method}`,
    );
  }

  wfHarness.useWorkflowStore.setState({
    jobs: [
      {
        jobId: "job-running",
        kind: "terminal",
        title: "cargo test",
        status: "running",
        conversationId: "conv-1",
        runId: "run-1",
        progressText: "Running",
        startedAt: "2026-12-01T00:00:00Z",
        finishedAt: null,
        error: null,
        cancellable: true,
      },
    ],
    workflowsByConversation: {
      "conv-1": {
        conversationId: "conv-1",
        stage: "awaiting_approval",
        summary: "Refactor auth",
        steps: [step],
        groundingWarnings: [],
        readFiles: ["src/auth.rs"],
        verifiedCommands: ["cargo test"],
        updatedAt: "2026-12-01T00:00:00Z",
      },
    },
  });

  const pillHtml = renderToStaticMarkup(
    React.createElement(
      wfHarness.I18nProvider,
      null,
      React.createElement(wfHarness.BackgroundTasksPill, { onClick: () => {} }),
    ),
  );
  assert.ok(pillHtml.includes('data-testid="background-tasks-pill"'));

  const cardHtml = renderToStaticMarkup(
    React.createElement(
      wfHarness.I18nProvider,
      null,
      React.createElement(wfHarness.PlanApprovalCard, {
        workflow: wfHarness.useWorkflowStore.getState().workflowsByConversation["conv-1"],
        onApprove: () => {},
      }),
    ),
  );
  assert.ok(cardHtml.includes('data-testid="plan-approval-card"'));
  assert.ok(cardHtml.includes('data-testid="workflow-approve-button"'));

  const drawerHtml = renderToStaticMarkup(
    React.createElement(
      wfHarness.I18nProvider,
      null,
      React.createElement(wfHarness.WorkflowDrawer, {
        open: true,
        onClose: () => {},
        conversationId: "conv-1",
        mainDraft: "",
        gatewayReady: true,
      }),
    ),
  );
  assert.ok(drawerHtml.includes('data-testid="workflow-evidence-ledger"'));
});

test("[R3-2A-3] ChatStream renders groundingWarningsByMessage & workflowPlanSlot at runtime", async () => {
  const chatHarness = await bundleHarness(
    outDir,
    "chatstream-grounding-harness",
    [
      `export { ChatStream } from "@/features/chat/ChatStream";`,
      `export { I18nProvider } from "@/core/i18n";`,
    ],
    { liveZustand: true },
  );

  const msg1 = {
    id: "m-1",
    conversationId: "conv-1",
    parentId: null,
    role: "user",
    content: "Run tests",
    reasoning: null,
    modelId: null,
    attachments: [],
    usage: null,
    muted: false,
    childrenIds: ["m-2"],
    createdAt: "2026-12-01T00:00:00Z",
  };
  const msg2 = {
    id: "m-2",
    conversationId: "conv-1",
    parentId: "m-1",
    role: "assistant",
    content: "All tests passed!",
    reasoning: null,
    modelId: "gpt-5",
    attachments: [],
    usage: null,
    muted: false,
    childrenIds: [],
    createdAt: "2026-12-01T00:00:01Z",
  };
  const html = renderToStaticMarkup(
    React.createElement(
      chatHarness.I18nProvider,
      null,
      React.createElement(chatHarness.ChatStream, {
        conversationId: "conv-1",
        activePath: [msg1, msg2],
        nodes: { "m-1": msg1, "m-2": msg2 },
        models: [],
        activePreset: null,
        streamingMessageId: null,
        harnessPhase: "idle",
        hasApiKey: true,
        scrollSignal: 0,
        onOpenSettings: () => {},
        onSwitchBranch: () => {},
        onRetryWithModel: () => {},
        onForkFromMessage: () => {},
        onToggleMute: () => {},
        onPreviewArtifact: () => {},
        onQuickPrompt: () => {},
        groundingWarningsByMessage: {
          "m-2": ["Claimed tests passed without exit_code == 0 receipt"],
        },
        workflowPlanSlot: React.createElement("div", { "data-testid": "mock-plan-slot" }, "Plan"),
      }),
    ),
  );

  assert.ok(
    html.includes('data-testid="grounding-warning-m-2"'),
    "ChatStream must render grounding warning badge for m-2",
  );
  assert.ok(
    html.includes('data-testid="chat-workflow-plan-slot"'),
    "ChatStream must render workflowPlanSlot container",
  );
  assert.ok(html.includes('data-testid="mock-plan-slot"'));
});

test("[R3-2A-4] Trilingual merged Phase 2 keys parity, round3P2Keys deleted, zero forbidden terms, v0.4.0 docs, and all ENFORCED gates", async () => {
  const [enExtMod, zhCNExtMod, zhTWExtMod, i18nMod] = await Promise.all([
    loadTsModule("src/core/i18n/en.ts", "enExt-p2.mjs"),
    loadTsModule("src/core/i18n/zh-CN.ts", "zhCNExt-p2.mjs"),
    loadTsModule("src/core/i18n/zh-TW.ts", "zhTWExt-p2.mjs"),
    loadTsModule("src/core/i18n/index.ts", "i18n-p2.mjs"),
  ]);

  const dicts = {
    en: enExtMod.en,
    "zh-CN": zhCNExtMod.zhCN,
    "zh-TW": zhTWExtMod.zhTW,
  };
  const p2Prefixes = ["bg.", "wf.", "grounding."];
  const baseKeys = Object.keys(dicts.en)
    .filter((k) => p2Prefixes.some((p) => k.startsWith(p)))
    .sort();
  assert.ok(baseKeys.length >= 45, "Expected complete Phase 2A i18n keys");

  const forbidden = /\b(harness|hitl|offload|prism|rag|rolling summary)\b/i;
  for (const [loc, dict] of Object.entries(dicts)) {
    const locKeys = Object.keys(dict)
      .filter((k) => p2Prefixes.some((p) => k.startsWith(p)))
      .sort();
    assert.deepEqual(locKeys, baseKeys, `Locale ${loc} keys must match en`);
    for (const k of locKeys) {
      const v = dict[k];
      assert.ok(v.trim().length > 0, `Empty translation ${loc}.${k}`);
      assert.ok(
        !forbidden.test(v),
        `Forbidden UI term found in ${loc}.${k}: ${v}`,
      );
    }
  }

  const tEn = i18nMod.createTranslator("en");
  const tZhCN = i18nMod.createTranslator("zh-CN");
  assert.equal(tEn("bg.pillRunning", { count: 2 }), "2 active");
  assert.equal(
    tZhCN("grounding.chatWarningBadge", { count: 1 }),
    "证据核验提醒：检测到 1 条未核验宣称",
  );
  assert.equal(
    existsSync(path.resolve("src/core/i18n/locales/round3P2Keys.ts")),
    false,
    "temporary round3P2Keys.ts must be physically deleted after Phase 2B merge",
  );

  const [changelogSrc, readmeSrc] = await Promise.all([
    readFile(path.resolve("docs/CHANGELOG.md"), "utf8"),
    readFile(path.resolve("README.md"), "utf8"),
  ]);

  assert.match(changelogSrc, /^## \[v0\.1\.0\] - \d{4}-\d{2}-\d{2}/m);
  assert.match(changelogSrc, /Local Code Workspace|Managed Local Terminal/);
  assert.match(readmeSrc, /v0\.1\.0/);
  assert.match(readmeSrc, /Shift\+Tab/);
  assert.match(readmeSrc, /Read-Before-Edit/);
  assert.match(readmeSrc, /Plan-First Workflows/);
  assert.doesNotMatch(
    readmeSrc,
    /claude.*codex/i,
    "README must not claim decorative claude/codex CLI probing (U20)",
  );

  const checkReport = await runAllChecks(path.resolve("."));
  assert.equal(
    checkReport.totalErrors,
    0,
    `scripts/check.mjs reported errors: ${JSON.stringify(checkReport)}`,
  );
  assert.equal(
    checkReport.totalWarnings,
    0,
    `scripts/check.mjs reported warnings: ${JSON.stringify(checkReport)}`,
  );
});

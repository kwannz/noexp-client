import test from "node:test";
import assert from "node:assert/strict";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";
import { runAllChecks } from "../scripts/check.mjs";

const outDir = path.resolve(".test-cache-round3-p2-ui");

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
  return import(
    `${path.join(outDir, outFileName)}?t=${Date.now()}-${Math.random()}`
  );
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

  const [storeSrc, pillSrc, cardSrc, drawerSrc] = await Promise.all([
    readFile(path.resolve("src/features/workflows/store.ts"), "utf8"),
    readFile(path.resolve("src/features/workflows/BackgroundTasksPill.tsx"), "utf8"),
    readFile(path.resolve("src/features/workflows/PlanApprovalCard.tsx"), "utf8"),
    readFile(path.resolve("src/features/workflows/WorkflowDrawer.tsx"), "utf8"),
  ]);

  assert.match(storeSrc, /ipc\.listen\("background:task_updated"/);
  assert.match(storeSrc, /ipc\.listBackgroundTasks\(\)/);
  assert.match(storeSrc, /ipc\.cancelBackgroundTask\(jobId\)/);
  assert.match(storeSrc, /ipc\.getWorkflowState\(conversationId\)/);
  assert.match(storeSrc, /ipc\.saveWorkflowPlan\(nextState\)/);
  assert.match(storeSrc, /ipc\.approveWorkflowPlan\(conversationId\)/);
  assert.match(storeSrc, /ipc\.advanceWorkflowStage\(conversationId,\s*stage\)/);

  assert.match(pillSrc, /data-testid="background-tasks-pill"/);
  assert.match(cardSrc, /data-testid="plan-approval-card"/);
  assert.match(cardSrc, /data-testid="workflow-approve-button"/);

  assert.match(drawerSrc, /if \(isImeComposing\(e\)\) return;/);
  assert.match(drawerSrc, /active && task\.cancellable/);
  assert.match(drawerSrc, /onOpenTrace/);
  assert.match(drawerSrc, /onSelectConversation/);
  assert.match(drawerSrc, /onWorkflowChanged/);
  assert.match(drawerSrc, /isWorkflowDraftDirty\(/);
  assert.match(drawerSrc, /buildWorkflowPlanPayload\(/);
  assert.match(drawerSrc, /data-testid="workflow-evidence-ledger"/);
});

test("[R3-2A-3] ChatStream supports groundingWarningsByMessage & workflowPlanSlot with Rule 4 isolation and <850L ceiling", async () => {
  const chatStreamSrc = await readFile(
    path.resolve("src/features/chat/ChatStream.tsx"),
    "utf8",
  );
  const lineCount = chatStreamSrc.split("\n").length;
  assert.ok(
    lineCount < 850,
    `ChatStream.tsx must stay strictly under 850 lines (got ${lineCount})`,
  );
  assert.match(chatStreamSrc, /groundingWarningsByMessage\?:/);
  assert.match(chatStreamSrc, /workflowPlanSlot\?:/);
  assert.match(chatStreamSrc, /data-testid=\{`grounding-warning-\$\{msg\.id\}`\}/);
  assert.match(chatStreamSrc, /data-testid="chat-workflow-plan-slot"/);
  assert.doesNotMatch(chatStreamSrc, /@\/features\/workflows\//);
});

test("[R3-2A-4] Trilingual merged Phase 2 keys parity, round3P2Keys deleted, zero forbidden terms, v0.4.0 docs, Rule 4 isolation, and 8/8 ENFORCED gates", async () => {
  const [enExtMod, zhCNExtMod, zhTWExtMod, i18nMod] = await Promise.all([
    loadTsModule("src/core/i18n/locales/enExt.ts", "enExt-p2.mjs"),
    loadTsModule("src/core/i18n/locales/zhCNExt.ts", "zhCNExt-p2.mjs"),
    loadTsModule("src/core/i18n/locales/zhTWExt.ts", "zhTWExt-p2.mjs"),
    loadTsModule("src/core/i18n/index.ts", "i18n-p2.mjs"),
  ]);

  const dicts = {
    en: enExtMod.enExt,
    "zh-CN": zhCNExtMod.zhCNExt,
    "zh-TW": zhTWExtMod.zhTWExt,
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
  await assert.rejects(
    () => readFile(path.resolve("src/core/i18n/locales/round3P2Keys.ts"), "utf8"),
    "temporary round3P2Keys.ts must be physically deleted after Phase 2B merge",
  );

  const [changelogSrc, readmeSrc, wfStoreSrc, wfPillSrc, wfCardSrc, wfDrawerSrc] =
    await Promise.all([
      readFile(path.resolve("docs/CHANGELOG.md"), "utf8"),
      readFile(path.resolve("README.md"), "utf8"),
      readFile(path.resolve("src/features/workflows/store.ts"), "utf8"),
      readFile(path.resolve("src/features/workflows/BackgroundTasksPill.tsx"), "utf8"),
      readFile(path.resolve("src/features/workflows/PlanApprovalCard.tsx"), "utf8"),
      readFile(path.resolve("src/features/workflows/WorkflowDrawer.tsx"), "utf8"),
    ]);

  assert.match(changelogSrc, /^## \[v0\.1\.0\] - \d{4}-\d{2}-\d{2}/m);
  assert.match(changelogSrc, /Local Code Workspace|Managed Local Terminal/);
  assert.match(readmeSrc, /v0\.1\.0/);
  assert.match(readmeSrc, /Shift\+Tab/);
  assert.match(readmeSrc, /Read-Before-Edit/);
  assert.match(readmeSrc, /Plan-First Workflows/);
  assert.match(readmeSrc, /claude.*codex/i);

  assert.doesNotMatch(
    wfStoreSrc + wfPillSrc + wfCardSrc + wfDrawerSrc,
    /@\/features\/(chat|terminal|workspace|settings|diagnostics|tasks|skills|schedules)\//,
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

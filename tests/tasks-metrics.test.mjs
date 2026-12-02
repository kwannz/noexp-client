import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-goal-p3-ui");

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

test("[Goal-3A] TodoList filtering/progress, hierarchical WorkTask tree bottom-up progress, cycle guard, and Skill checklist split", async () => {
  const taskMod = await loadTsModule(
    "src/features/tasks/taskLogic.ts",
    "taskLogic.mjs",
  );

  // Todos
  const todos = [
    { ...taskMod.createBlankTodo("Ship v0.3.0", "urgent", ["release"]), done: false },
    { ...taskMod.createBlankTodo("Write docs", "low", ["docs"]), done: true },
    { ...taskMod.createBlankTodo("Check metrics", "high", ["release"]), done: false },
  ];
  assert.deepEqual(taskMod.computeTodoProgress(todos), {
    done: 1,
    total: 3,
    pct: 33,
  });
  const activeRelease = taskMod.filterTodos(todos, {
    includeDone: false,
    tag: "release",
  });
  assert.equal(activeRelease.length, 2);
  assert.equal(activeRelease[0].priority, "urgent");

  // Hierarchical WorkTask tree + bottom-up progressPct
  const rootTask = {
    ...taskMod.createBlankWorkTask(null),
    id: "t-root",
    title: "Release v0.3.0",
    assignedRole: "software_engineer",
    tags: ["release"],
  };
  const childA = {
    ...taskMod.createBlankWorkTask("t-root"),
    id: "t-a",
    title: "Run E2E suite",
    status: "done",
    progressPct: 100,
  };
  const childB = {
    ...taskMod.createBlankWorkTask("t-root"),
    id: "t-b",
    title: "Verify metrics",
    status: "todo",
    progressPct: 0,
  };
  const grandB1 = {
    ...taskMod.createBlankWorkTask("t-b"),
    id: "t-b1",
    title: "Check kernel LOC",
    status: "done",
    progressPct: 100,
  };
  const grandB2 = {
    ...taskMod.createBlankWorkTask("t-b"),
    id: "t-b2",
    title: "Check reuse table",
    status: "todo",
    progressPct: 0,
  };

  const all = [rootTask, childA, childB, grandB1, grandB2];
  const tree = taskMod.buildWorkTaskTree(all);
  assert.equal(tree.length, 1);
  // grandB1=100, grandB2=0 -> childB=50; childA=100, childB=50 -> root=75
  assert.equal(tree[0].children[1].computedProgressPct, 50);
  assert.equal(tree[0].computedProgressPct, 75);

  // Cycle detection
  assert.equal(taskMod.wouldCreateTaskCycle(all, "t-root", "t-root"), true);
  assert.equal(taskMod.wouldCreateTaskCycle(all, "t-root", "t-b2"), true);
  assert.equal(taskMod.wouldCreateTaskCycle(all, "t-a", "t-b"), false);

  // Skill checklist expansion
  const generated = taskMod.expandSkillChecklistToSubtasks(rootTask, {
    title: "Research Review",
    recommendedRole: "research_scientist",
    tags: ["research"],
    checklist: ["Check primary sources", "Verify citations"],
  });
  assert.equal(generated.length, 2);
  assert.equal(generated[0].parentId, "t-root");
  assert.equal(generated[0].assignedRole, "research_scientist");
  assert.ok(generated[0].tags.includes("research"));
  assert.ok(generated[0].tags.includes("release"));
});

test("[Goal-3A] CodeMetricsTab breakdown & Rule 10 health, VersionTab semver validation & CHANGELOG draft", async () => {
  const [codeMod, verMod] = await Promise.all([
    loadTsModule(
      "src/features/monitor/CodeMetricsTab.tsx",
      "CodeMetricsTab.mjs",
    ),
    loadTsModule("src/features/monitor/VersionTab.tsx", "VersionTab.mjs"),
  ]);

  const snap = {
    totalFiles: 120,
    totalLoc: 40000,
    rustLoc: 20000,
    tsLoc: 14000,
    testLoc: 6000,
    kernelLoc: 1416,
    maxFileLoc: 955,
    maxFilePath: "src/features/chat/Composer.tsx",
    completenessPct: 100,
    topReused: [
      { modulePath: "src/ui/primitives.tsx", importCount: 28, lines: 523 },
    ],
    generatedAt: "2026-12-01T07:35:00Z",
  };
  const breakdown = codeMod.computeLocBreakdown(snap);
  assert.equal(breakdown[0].pct, 50);
  assert.equal(breakdown[1].pct, 35);
  assert.equal(breakdown[2].pct, 15);

  const health = codeMod.evaluateRule10Health(snap);
  assert.equal(health.maxFileOk, true);
  assert.equal(health.completenessPct, 100);
  // KERNEL-CAP-02: the kernel cap is per file (1,500, pnpm check rule 15) with no total limit,
  // and the snapshot only carries the kernel total, so no kernel health/percentage is derived.
  assert.deepEqual(Object.keys(health).sort(), ["completenessPct", "maxFileOk", "maxFilePct"]);

  // The kernel total is shown as a plain line count in every locale, with no "/ limit".
  const i18nMod = await loadTsModule("src/core/i18n/index.ts", "i18n-cm.mjs");
  for (const [locale, expected] of [
    ["en", "1416 lines"],
    ["zh-CN", "1416 行"],
    ["zh-TW", "1416 行"],
  ]) {
    const t = i18nMod.createTranslator(locale);
    assert.equal(t("codeMetrics.kernelLines", { loc: snap.kernelLoc }), expected);
    assert.notEqual(t("codeMetrics.kernelTotal"), "codeMetrics.kernelTotal", `${locale} label`);
  }

  assert.equal(verMod.isValidSemverTag("v0.3.0"), true);
  assert.equal(verMod.isValidSemverTag("v1.2.3-rc.1"), true);
  assert.equal(verMod.isValidSemverTag("0.3.0"), false);
  assert.equal(verMod.isValidSemverTag("v0.3"), false);

  const md = verMod.buildChangelogEntryDraft({
    tag: "v0.4.0",
    summary: "Next iteration",
    changes: ["Added feature A", "Fixed bug B"],
    date: "2026-12-02",
  });
  assert.match(md, /^## \[v0\.4\.0\] - 2026-12-02/);
  assert.match(md, /- Added feature A/);
});

test("[Goal-3B] CHANGELOG.md, README.md, trilingual catalog parity, goalP3Keys deleted, IME guard, Rule 4 isolation, and 8/8 ENFORCED gates", async () => {
  assert.equal(
    existsSync(path.join(rootDir, "src/core/i18n/locales/goalP3Keys.ts")),
    false,
    "Temporary goalP3Keys.ts must be deleted in Phase 3B after merging into locales/*Ext.ts",
  );

  const [enExtMod, zhCNExtMod, zhTWExtMod, changelog, readme, tasksMod, monMod] =
    await Promise.all([
      loadTsModule("src/core/i18n/en.ts", "enExt.mjs"),
      loadTsModule("src/core/i18n/zh-CN.ts", "zhCNExt.mjs"),
      loadTsModule("src/core/i18n/zh-TW.ts", "zhTWExt.mjs"),
      readFile(path.join(rootDir, "docs/CHANGELOG.md"), "utf8"),
      readFile(path.join(rootDir, "README.md"), "utf8"),
      loadTsModule("src/features/tasks/TasksDrawer.tsx", "tasksDrawer-tm.mjs"),
      loadTsModule("src/features/monitor/MonitorDrawer.tsx", "monitorDrawer-tm.mjs"),
    ]);

  // CHANGELOG consolidates all milestones into v0.1.0
  assert.match(changelog, /## \[v0\.1\.0\]/);
  assert.match(changelog, /Cross-Platform & Web Shell Hardening/);
  assert.match(changelog, /TodoList, Hierarchical TaskList/);

  // README covers new v0.3.0 capabilities & links CHANGELOG
  for (const term of [
    "docs/CHANGELOG.md",
    "Web session",
    "Feedback",
    "Skills Library",
    "Scheduled Tasks",
    "TodoList",
  ]) {
    assert.ok(readme.includes(term), `README.md must mention '${term}'`);
  }

  // Trilingual parity across the catalog & zero forbidden terms
  const enKeys = Object.keys(enExtMod.en).sort();
  assert.ok(enKeys.length >= 240);
  assert.deepEqual(Object.keys(zhCNExtMod.zhCN).sort(), enKeys);
  assert.deepEqual(Object.keys(zhTWExtMod.zhTW).sort(), enKeys);
  for (const requiredKey of [
    "nav.tasksTooltip",
    "tasks.title",
    "monitorTabs.code",
    "codeMetrics.totalLoc",
    "versions.draftTitle",
  ]) {
    assert.ok(
      enKeys.includes(requiredKey),
      `Missing Phase 3B key in en: ${requiredKey}`,
    );
  }

  // The context budget names its rolling summary on purpose; these three keys were never
  // part of the scanned set before the catalog split (HOTSPOT-I18N-01).
  const rollingSummaryKeys = new Set(["budget.layer.summary", "budget.rollingSummary", "toast.historyCompacted"]);
  const forbidden = /\b(harness|HITL|offload|Prism|RAG|rolling summary)\b/i;
  for (const [loc, dict] of [
    ["en", enExtMod.en],
    ["zh-CN", zhCNExtMod.zhCN],
    ["zh-TW", zhTWExtMod.zhTW],
  ]) {
    for (const [k, v] of Object.entries(dict)) {
      if (rollingSummaryKeys.has(k)) continue;
      assert.doesNotMatch(
        v,
        forbidden,
        `Forbidden term in ${loc}[${k}]: ${v}`,
      );
    }
  }

  // Runtime rendering of TasksDrawer and MonitorDrawer (incl. CodeMetrics / Versions tabs)
  const tasksHtml = renderToStaticMarkup(
    React.createElement(tasksMod.TasksDrawer, { open: true, onClose: () => {} }),
  );
  assert.ok(tasksHtml.length > 0, "TasksDrawer must render when open");
  const monHtml = renderToStaticMarkup(
    React.createElement(monMod.MonitorDrawer, { open: true, onClose: () => {} }),
  );
  assert.ok(monHtml.length > 0, "MonitorDrawer must render when open");
  const escapedCodeTab = enExtMod.en["monitorTabs.code"].replaceAll("&", "&amp;");
  assert.ok(
    monHtml.includes(escapedCodeTab) ||
      monHtml.includes(zhCNExtMod.zhCN["monitorTabs.code"]),
    "MonitorDrawer must render Code Metrics tab",
  );
  assert.ok(
    monHtml.includes(enExtMod.en["monitorTabs.versions"]) ||
      monHtml.includes(zhCNExtMod.zhCN["monitorTabs.versions"]),
    "MonitorDrawer must render Versions tab",
  );

  const { runAllChecks } = await import("../scripts/check.mjs");
  const report = await runAllChecks(rootDir);
  assert.equal(report.totalErrors, 0, "All ENFORCED gates must report 0 errors");
  assert.equal(report.totalWarnings, 0, "All ENFORCED gates must report 0 warnings");
});

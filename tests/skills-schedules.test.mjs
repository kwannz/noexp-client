import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { rm } from "node:fs/promises";
import path from "node:path";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { build } from "vite";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";

const rootDir = path.resolve(".");
const outDir = path.resolve(".test-cache-goal-p2-ui");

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

test("[Goal-2A] Skills filtering, duplication, validation, and JSON/Markdown export-import round-trip", async () => {
  const skillMod = await loadTsModule(
    "src/features/skills/skillLogic.ts",
    "skillLogic.mjs",
  );

  const sampleSkills = [
    {
      ...skillMod.createBlankSkillDraft(),
      id: "sk-research",
      title: "Literature Synthesis",
      subtitle: "Compare academic papers rigorously",
      category: "research",
      tags: ["paper", "citation"],
      version: "2.1.0",
      recommendedRole: "research_scientist",
      systemPrompt: "Synthesize papers with primary evidence.",
      checklist: ["Extract claims", "Verify citations"],
      usageCount: 12,
    },
    {
      ...skillMod.createBlankSkillDraft(),
      id: "sk-dev",
      title: "PR Security Audit",
      subtitle: "Review diff for auth and race bugs",
      category: "development",
      tags: ["security", "review"],
      version: "1.4.0",
      recommendedRole: "software_engineer",
      systemPrompt: "Audit code diff thoroughly.",
      checklist: ["Check boundaries", "Check error paths"],
      usageCount: 8,
    },
  ];

  assert.equal(
    skillMod.filterSkills(sampleSkills, { category: "research" }).length,
    1,
  );
  assert.equal(
    skillMod.filterSkills(sampleSkills, { tag: "security" })[0].id,
    "sk-dev",
  );
  assert.equal(
    skillMod.filterSkills(sampleSkills, { query: "citations" })[0].id,
    "sk-research",
  );
  assert.deepEqual(skillMod.collectAllSkillTags(sampleSkills), [
    "citation",
    "paper",
    "review",
    "security",
  ]);

  const dup = skillMod.duplicateSkillAsCustom(sampleSkills[0]);
  assert.notEqual(dup.id, sampleSkills[0].id);
  assert.match(dup.title, /\(Copy\)$/);
  assert.equal(dup.usageCount, 0);

  // JSON round-trip
  const jsonText = skillMod.exportSkillsToJson(sampleSkills);
  const jsonParsed = skillMod.parseImportedSkills(jsonText);
  assert.equal(jsonParsed.ok, true);
  assert.equal(jsonParsed.skills.length, 2);
  assert.deepEqual(jsonParsed.skills[0].checklist, [
    "Extract claims",
    "Verify citations",
  ]);

  // Markdown round-trip
  const mdText = skillMod.exportSkillsToMarkdown(sampleSkills);
  const mdParsed = skillMod.parseImportedSkills(mdText);
  assert.equal(mdParsed.ok, true);
  assert.equal(mdParsed.skills.length, 2);
  assert.equal(mdParsed.skills[1].category, "development");
  assert.equal(mdParsed.skills[1].recommendedRole, "software_engineer");

  // Malformed payload rejected cleanly
  const bad = skillMod.parseImportedSkills("{invalid-json");
  assert.equal(bad.ok, false);
});

test("[Goal-2A] Schedules 5-field Cron validation, interval math, and job validation", async () => {
  const schedMod = await loadTsModule(
    "src/features/schedules/scheduleLogic.ts",
    "scheduleLogic.mjs",
  );

  for (const expr of [
    "*/15 * * * *",
    "0 9 * * 1-5",
    "30 23 1,15 1-12 0,7",
    "0-30/10 8-18 * * 1-5",
  ]) {
    const res = schedMod.validateCronExpr(expr);
    assert.equal(res.valid, true, `Expected valid cron '${expr}': ${res.reason}`);
  }

  for (const badExpr of [
    "",
    "0 9 * *", // only 4 fields
    "0 9 * * * *", // 6 fields
    "60 9 * * *", // minute out of range
    "0 24 * * *", // hour out of range
    "*/0 * * * *", // zero step
    "0 18-9 * * *", // inverted range
    "0 9 * * 8", // dow out of range
  ]) {
    const res = schedMod.validateCronExpr(badExpr);
    assert.equal(res.valid, false, `Expected invalid cron '${badExpr}'`);
  }

  assert.equal(schedMod.toIntervalSeconds(2, "hours"), 7200);
  assert.deepEqual(schedMod.fromIntervalSeconds(7200), {
    value: 2,
    unit: "hours",
  });
  assert.deepEqual(schedMod.fromIntervalSeconds(300), {
    value: 5,
    unit: "minutes",
  });

  const job = {
    ...schedMod.createBlankScheduleJob(),
    name: "Daily Research Digest",
    prompt: "Summarize arXiv updates",
    roleId: "research_scientist",
    trigger: { kind: "cron", expr: "0 9 * * 1-5" },
  };
  assert.equal(schedMod.validateScheduleJob(job), null);
  assert.ok(
    schedMod.validateScheduleJob({
      ...job,
      trigger: { kind: "interval", secs: 5 },
    }),
  );
  assert.ok(
    schedMod.validateScheduleJob({
      ...job,
      trigger: { kind: "once", runAt: "not-a-date" },
    }),
  );
});

test("[Goal-2B] Composer non-destructive Skill injection, Sidebar multi-tags, specialist roles, trilingual catalog parity, goalP2Keys deleted, Rule 4 isolation, and 8/8 ENFORCED gates", async () => {
  assert.equal(
    existsSync(path.join(rootDir, "src/core/i18n/locales/goalP2Keys.ts")),
    false,
    "Temporary goalP2Keys.ts must be deleted in Phase 2B after merging into locales/*Ext.ts",
  );

  const [rolesMod, helperMod, enExtMod, zhCNExtMod, zhTWExtMod] =
    await Promise.all([
      loadTsModule("src/core/delegateRoles.ts", "delegateRoles.mjs"),
      loadTsModule("src/core/skillHelpers.ts", "skillHelpers.mjs"),
      loadTsModule("src/core/i18n/en.ts", "enExt.mjs"),
      loadTsModule("src/core/i18n/zh-CN.ts", "zhCNExt.mjs"),
      loadTsModule("src/core/i18n/zh-TW.ts", "zhTWExt.mjs"),
    ]);

  // Specialist role IDs aligned with backend + EN/ZH alias normalization
  for (const roleId of [
    "research_scientist",
    "software_engineer",
    "operations_specialist",
    "researcher",
    "builder",
    "operator",
    "verifier",
    "general",
  ]) {
    assert.ok(rolesMod.SPECIALIST_ROLE_IDS.includes(roleId));
  }
  assert.equal(
    rolesMod.normalizeDelegateRole("科研专家"),
    "research_scientist",
  );
  assert.equal(rolesMod.normalizeDelegateRole("swe"), "software_engineer");
  assert.equal(
    rolesMod.normalizeDelegateRole("运维专家"),
    "operations_specialist",
  );

  // Non-destructive mergeSkillIntoDraft preserves user draft!
  const skill = {
    title: "Release Checklist",
    subtitle: "Verify build artifacts",
    checklist: ["Run tests", "Check changelog"],
  };
  const emptyMerge = helperMod.mergeSkillIntoDraft("", skill);
  assert.equal(emptyMerge.mode, "populated");
  assert.match(emptyMerge.nextDraft, /\[Release Checklist\]/);
  assert.match(emptyMerge.nextDraft, /1\. Run tests/);

  const existingMerge = helperMod.mergeSkillIntoDraft(
    "Please inspect my draft PR #42",
    skill,
  );
  assert.equal(existingMerge.mode, "appended");
  assert.ok(
    existingMerge.nextDraft.startsWith("Please inspect my draft PR #42"),
  );
  assert.match(existingMerge.nextDraft, /2\. Check changelog/);

  // Trilingual parity across the catalog & zero forbidden terms
  const enKeys = Object.keys(enExtMod.en).sort();
  assert.ok(enKeys.length >= 160);
  assert.deepEqual(Object.keys(zhCNExtMod.zhCN).sort(), enKeys);
  assert.deepEqual(Object.keys(zhTWExtMod.zhTW).sort(), enKeys);
  for (const requiredKey of [
    "nav.skillsTooltip",
    "skills.title",
    "schedules.title",
    "sidebarTags.allTags",
    "composerSkill.button",
    "delegate.role.research_scientist",
    "delegate.role.software_engineer",
    "delegate.role.operations_specialist",
  ]) {
    assert.ok(
      enKeys.includes(requiredKey),
      `Missing Phase 2B key in en: ${requiredKey}`,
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

  // Runtime rendering of SkillsDrawer & SchedulesDrawer + transport tag API
  const [skillsMod, schedMod, transportMod] = await Promise.all([
    loadTsModule("src/features/skills/SkillsDrawer.tsx", "skillsDrawer-ss.mjs"),
    loadTsModule("src/features/schedules/SchedulesDrawer.tsx", "schedulesDrawer-ss.mjs"),
    loadTsModule("src/core/transport/index.ts", "transport-ss.mjs"),
  ]);
  assert.equal(typeof transportMod.ipc.updateConversationTags, "function");
  assert.ok(
    renderToStaticMarkup(
      React.createElement(skillsMod.SkillsDrawer, { open: true, onClose: () => {} }),
    ).length > 0,
  );
  assert.ok(
    renderToStaticMarkup(
      React.createElement(schedMod.SchedulesDrawer, { open: true, onClose: () => {} }),
    ).length > 0,
  );

  const { runAllChecks } = await import("../scripts/check.mjs");
  const report = await runAllChecks(rootDir);
  assert.equal(report.totalErrors, 0, "All ENFORCED gates must report 0 errors");
  assert.equal(report.totalWarnings, 0, "All ENFORCED gates must report 0 warnings");
});

test("[CREAO-04] reuse a chosen chat request as a paused, editable job in its original conversation", async () => {
  const schedMod = await loadTsModule(
    "src/features/schedules/scheduleLogic.ts",
    "scheduleFromRequest.mjs",
  );
  const conversation = { id: "main", title: "交付检查", skillId: "review", activeModel: "local-model" };
  const node = (id, role, content, conversationId = "main") => ({ id, role, content, conversationId });
  const tree = {
    conversation,
    activePath: [
      node("u1", "user", "  列出还未通过的检查\n并注明负责人。  "),
      node("a1", "assistant", "好的"),
      node("u2", "user", "   "),
      node("u3", "user", "再按严重程度排序"),
    ],
  };

  const requests = schedMod.listReusableRequests(tree, "main");
  assert.deepEqual(requests.map((m) => m.id), ["u3", "u1"], "newest user request first, blank and assistant turns skipped");
  assert.deepEqual(schedMod.listReusableRequests(tree, "other"), [], "a tree of another conversation offers nothing");
  assert.deepEqual(schedMod.listReusableRequests(null, "main"), []);

  const job = schedMod.createScheduleFromRequest(conversation, requests[1]);
  assert.equal(job.prompt, "列出还未通过的检查\n并注明负责人。");
  assert.equal(job.name, conversation.title);
  assert.equal(job.model, conversation.activeModel);
  assert.equal(job.skillId, conversation.skillId);
  assert.equal(job.conversationId, conversation.id);
  assert.equal(job.enabled, false, "a reused request starts paused");
  assert.equal(job.nextRunAt, null);
  assert.equal(schedMod.validateScheduleJob(job), null, "the prefilled job is saveable as-is");
  assert.equal(schedMod.createScheduleFromRequest(conversation, { ...requests[1], conversationId: "side" }), null);
  assert.equal(schedMod.createScheduleFromRequest(conversation, { ...requests[1], content: "  " }), null);
  assert.equal(schedMod.createScheduleFromRequest(conversation, { ...requests[1], role: "assistant" }), null);
});

test("[CREAO-04] the schedules panel offers the open conversation's requests and hides them for another conversation", async () => {
  const drawerMod = await loadTsModule(
    "src/features/schedules/SchedulesDrawer.tsx",
    "schedulesDrawerReuse.mjs",
  );
  const conversation = { id: "main", title: "交付检查", skillId: null, activeModel: "local-model" };
  const activeTree = {
    conversation,
    activePath: [
      { id: "u1", role: "user", content: "列出还未通过的检查", conversationId: "main" },
      { id: "a1", role: "assistant", content: "好的", conversationId: "main" },
    ],
  };
  const render = (activeConversationId) =>
    renderToStaticMarkup(
      React.createElement(drawerMod.SchedulesDrawer, {
        open: true,
        onClose: () => {},
        embedded: true,
        activeConversationId,
        activeTree,
      }),
    );
  const shown = render("main");
  assert.match(shown, /<option value="u1">列出还未通过的检查<\/option>/);
  assert.doesNotMatch(shown, /<option value="a1">/);
  assert.doesNotMatch(render("other"), /<option value="u1">/);
});

test("[CREAO-10] a task file carries the definition only and imports as a new, paused, unbound job", async () => {
  const sched = await loadTsModule("src/features/schedules/scheduleLogic.ts", "schedulePortable.mjs");
  const original = {
    ...sched.createBlankScheduleJob(), name: "Notes", prompt: "Summarise the release", skillId: "review",
    roleId: "builder", model: "local-model", timeoutSecs: 90, conversationId: "private-chat", runCount: 9,
    lastStatus: "completed", lastRunAt: "2026-01-01T00:00:00Z", nextRunAt: "2026-01-02T00:00:00Z",
    enabled: true, tags: ["release"], trigger: { kind: "cron", expr: "0 9 * * 1-5" },
  };
  const file = JSON.parse(sched.exportScheduleDefinition(original));
  assert.equal(file.format, "noexp.schedule");
  assert.equal(file.version, 1);
  assert.deepEqual(Object.keys(file.job).sort(),
    ["model", "name", "prompt", "roleId", "skillId", "tags", "timeoutSecs", "trigger"]);

  // Fields that belong to this device are ignored even if a file carries them.
  const crafted = JSON.stringify({ ...file, job: { ...file.job, id: "overwrite-me", conversationId: "x",
    enabled: true, runCount: 4, lastStatus: "failed", nextRunAt: "2030-01-01T00:00:00Z" } });
  const first = sched.importScheduleDefinition(crafted);
  const second = sched.importScheduleDefinition(crafted);
  assert.notEqual(first.id, "overwrite-me");
  assert.notEqual(first.id, second.id, "each import is a separate job");
  assert.equal(first.enabled, false);
  assert.equal(first.conversationId, null);
  assert.equal(first.runCount, 0);
  assert.equal(first.lastStatus, null);
  assert.equal(first.nextRunAt, null);
  for (const key of ["name", "prompt", "skillId", "roleId", "model", "timeoutSecs", "trigger", "tags"]) {
    assert.deepEqual(first[key], original[key], key);
  }

  // Every rejection names one reason the Schedules tab translates; no English text from the
  // parser or the checks reaches the zh-CN or zh-TW interface.
  const broken = [
    ["not json", "notJson", undefined],
    [JSON.stringify([]), "notTaskFile", undefined],
    [JSON.stringify({ ...file, format: "other" }), "notTaskFile", undefined],
    [JSON.stringify({ ...file, version: 2 }), "unsupportedVersion", undefined],
    [JSON.stringify({ ...file, job: "x" }), "noJob", undefined],
    [JSON.stringify({ ...file, job: { ...file.job, trigger: { kind: "interval", secs: 1 } } }), "invalidJob", undefined],
    [JSON.stringify({ ...file, job: { ...file.job, trigger: { kind: "cron", expr: "every day" } } }), "invalidJob", undefined],
    [JSON.stringify({ ...file, job: { ...file.job, trigger: { kind: "weekly" } } }), "badTrigger", undefined],
    [JSON.stringify({ ...file, job: { ...file.job, tags: [1] } }), "badTags", undefined],
    [JSON.stringify({ ...file, job: { ...file.job, prompt: "  " } }), "invalidJob", undefined],
    [JSON.stringify({ ...file, job: { ...file.job, prompt: 7 } }), "badField", "prompt"],
    [JSON.stringify({ ...file, job: { ...file.job, timeoutSecs: 0 } }), "badTimeout", undefined],
  ];
  for (const [text, reason, field] of broken) {
    assert.throws(() => sched.importScheduleDefinition(text), (err) => {
      assert.ok(err instanceof sched.ScheduleFileError, text);
      assert.equal(err.reason, reason, text);
      assert.equal(err.field, field, text);
      return true;
    });
  }

  const i18n = await loadTsModule("src/core/i18n/index.ts", "schedulePortableI18n.mjs");
  const reasons = new Set(broken.map(([, reason]) => reason));
  assert.deepEqual([...reasons].sort(), Object.keys(sched.SCHEDULE_FILE_REASON_KEYS).sort());
  for (const locale of ["en", "zh-CN", "zh-TW"]) {
    const t = i18n.createTranslator(locale);
    for (const [reason, key] of Object.entries(sched.SCHEDULE_FILE_REASON_KEYS)) {
      const text = t(key, { field: "prompt" });
      assert.notEqual(text, key, `${locale} ${reason}`);
      assert.doesNotMatch(text, /\{field\}/, `${locale} ${reason}`);
      if (locale !== "en") assert.match(text, /[\u4e00-\u9fff]/, `${locale} ${reason} is translated`);
    }
  }
});

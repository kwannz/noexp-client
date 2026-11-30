import test from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { readFile, rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";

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
  return import(
    `${path.join(outDir, outFileName)}?t=${Date.now()}-${Math.random()}`
  );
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

test("[Goal-2B] Composer non-destructive Skill injection, Sidebar multi-tags, specialist roles, trilingual locales/*Ext parity, goalP2Keys deleted, Rule 4 isolation, and 8/8 ENFORCED gates", async () => {
  assert.equal(
    existsSync(path.join(rootDir, "src/core/i18n/locales/goalP2Keys.ts")),
    false,
    "Temporary goalP2Keys.ts must be deleted in Phase 2B after merging into locales/*Ext.ts",
  );

  const [rolesMod, helperMod, enExtMod, zhCNExtMod, zhTWExtMod] =
    await Promise.all([
      loadTsModule("src/core/delegateRoles.ts", "delegateRoles.mjs"),
      loadTsModule("src/core/skillHelpers.ts", "skillHelpers.mjs"),
      loadTsModule("src/core/i18n/locales/enExt.ts", "enExt.mjs"),
      loadTsModule("src/core/i18n/locales/zhCNExt.ts", "zhCNExt.mjs"),
      loadTsModule("src/core/i18n/locales/zhTWExt.ts", "zhTWExt.mjs"),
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

  // Trilingual parity across locales/*Ext.ts & zero forbidden terms
  const enKeys = Object.keys(enExtMod.enExt).sort();
  assert.ok(enKeys.length >= 160);
  assert.deepEqual(Object.keys(zhCNExtMod.zhCNExt).sort(), enKeys);
  assert.deepEqual(Object.keys(zhTWExtMod.zhTWExt).sort(), enKeys);
  for (const requiredKey of [
    "nav.skillsTooltip",
    "nav.schedulesTooltip",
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
      `Missing Phase 2B key in enExt: ${requiredKey}`,
    );
  }

  const forbidden = /\b(harness|HITL|offload|Prism|RAG|rolling summary)\b/i;
  for (const [loc, dict] of [
    ["en", enExtMod.enExt],
    ["zh-CN", zhCNExtMod.zhCNExt],
    ["zh-TW", zhTWExtMod.zhTWExt],
  ]) {
    for (const [k, v] of Object.entries(dict)) {
      assert.doesNotMatch(
        v,
        forbidden,
        `Forbidden term in ${loc}Ext[${k}]: ${v}`,
      );
    }
  }

  // Rule 4 feature-isolation, D-01 IME guard, and Rule 10 line ceiling
  const [skillsSrc, schedSrc, sidebarSrc, composerSrc] = await Promise.all([
    readFile(path.join(rootDir, "src/features/skills/SkillsDrawer.tsx"), "utf8"),
    readFile(
      path.join(rootDir, "src/features/schedules/SchedulesDrawer.tsx"),
      "utf8",
    ),
    readFile(path.join(rootDir, "src/features/sidebar/Sidebar.tsx"), "utf8"),
    readFile(path.join(rootDir, "src/features/chat/Composer.tsx"), "utf8"),
  ]);

  assert.match(skillsSrc, /isImeComposing\(/);
  assert.match(schedSrc, /isImeComposing\(/);
  assert.match(sidebarSrc, /isImeComposing\(/);
  assert.match(sidebarSrc, /updateConversationTags/);
  assert.match(composerSrc, /mergeSkillIntoDraft\(/);
  assert.ok(
    composerSrc.split("\n").length <= 1000,
    "Composer.tsx must remain <= 1000 lines",
  );

  assert.doesNotMatch(skillsSrc, /@\/features\/(schedules|sidebar|chat|diagnostics)/);
  assert.doesNotMatch(schedSrc, /@\/features\/(skills|sidebar|chat|diagnostics)/);
  assert.doesNotMatch(sidebarSrc, /@\/features\/(skills|schedules|chat|diagnostics)/);
  assert.doesNotMatch(composerSrc, /@\/features\/(skills|schedules|sidebar|diagnostics)/);

  const { runAllChecks } = await import("../scripts/check.mjs");
  const report = await runAllChecks(rootDir);
  assert.equal(report.totalErrors, 0, "All 8 ENFORCED gates must report 0 errors");
  assert.equal(report.totalWarnings, 0, "All 8 ENFORCED gates must report 0 warnings");
});

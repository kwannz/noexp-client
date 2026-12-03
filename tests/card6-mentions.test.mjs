import test from "node:test";
import assert from "node:assert/strict";
import { rm } from "node:fs/promises";
import path from "node:path";
import { build } from "vite";
import { importBuiltFile } from "../scripts/lib/import-built.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const outDir = scratchDir("card6-mentions");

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

test("[Card 6.3] M6 parseAtMentions handles 0, 1, N role mentions, localized names, @skill preload, and atomic Backspace", async () => {
  const mod = await loadTsModule("src/core/atMentions.ts", "atMentions.mjs");
  const skills = [
    { id: "deploy-helper", title: "Deploy Helper" },
    { id: "sql-audit", title: "SQL Audit" },
  ];

  assert.equal(mod.M6_ROLE_CARDS.length, 8);
  assert.deepEqual(
    mod.M6_ROLE_CARDS.map((r) => r.roleId),
    [
      "researcher",
      "research_scientist",
      "software_engineer",
      "builder",
      "operator",
      "operations_specialist",
      "verifier",
      "general",
    ],
  );

  // 0 mentions -> normal main model
  const none = mod.parseAtMentions("Summarize this file", skills);
  assert.deepEqual(none.directDelegations, []);
  assert.deepEqual(none.preloadSkills, []);

  // 1 mention (Chinese) -> full text minus tag
  const oneZh = mod.parseAtMentions("请 @研究员 查一下 Rust 2024 edition 变更", skills);
  assert.deepEqual(oneZh.directDelegations, [
    { roleId: "researcher", task: "请 查一下 Rust 2024 edition 变更" },
  ]);

  // 1 mention (English + @skill preload)
  const oneEn = mod.parseAtMentions("@SoftwareEngineer @deploy-helper Fix the failing build", skills);
  assert.deepEqual(oneEn.directDelegations, [
    { roleId: "software_engineer", task: "@deploy-helper Fix the failing build" },
  ]);
  assert.deepEqual(oneEn.preloadSkills, ["deploy-helper"]);

  // N mentions -> each mention owns text up to the next mention
  const multi = mod.parseAtMentions(
    "@研究员 调研 SQLite WAL 锁行为 @软件工程师 给出最小修复补丁 @审核员 核查验收标准",
    skills,
  );
  assert.deepEqual(multi.directDelegations, [
    { roleId: "researcher", task: "调研 SQLite WAL 锁行为" },
    { roleId: "software_engineer", task: "给出最小修复补丁" },
    { roleId: "verifier", task: "核查验收标准" },
  ]);

  // Atomic Backspace removes whole @研究员 token
  const draft = "请 @研究员 ";
  const back = mod.removeAtomicRoleTokenBeforeCursor(draft, draft.length);
  assert.deepEqual(back, { nextValue: "请 ", nextCursor: 2 });
});

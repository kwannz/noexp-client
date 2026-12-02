import test from "node:test";
import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { bundleAndImport } from "./helpers/ssr.mjs";
import { checkI18nCatalog } from "../scripts/check-i18n.mjs";

const outDir = path.resolve(".test-cache-i18n-catalog");

test.after(async () => {
  await rm(outDir, { recursive: true, force: true });
});

// tests/data/i18n-catalog-snapshot.json was written by running createTranslator over every
// key of the catalogs as they were before HOTSPOT-I18N-01 split them by namespace
// (src/core/i18n/en.ts, zh-CN.ts, zh-TW.ts and locales/*.ts at 00065ef0).
// Keys deleted with their feature since then are removed from the snapshot in the same
// commit (DOC-E06: codeMetrics.completeness; EMBED-DEL-01: memory.embeddingModel,
// memory.embeddingDim, memory.keywordOnly; UI-04-REG: the duplicate tool entries' sidebar.quick*,
// settings.governanceTitle/openRules/openRoles/openPlugins, workspace.drawerTitle/drawerSubtitle and
// nav.monitorTooltip/feedbackTooltip/schedulesTooltip/workflowsItem). UI-04-REG also added
// browser.tabName and moved the Settings shortcut out of nav.settingsTooltip into the tool registry.
// INFRA-07b added worktreeCleanup.notice, worktreeCleanup.hint and worktreeCleanup.unknown;
// INFRA-07c added the six worktreeCleanup.step.* labels, worktreeCleanup.repository, worktreeCleanup.branch and worktreeCleanup.notCheckedAgain.
// CREAO-UI-01 deleted nav.systemMenu (the System menu became the sidebar's More menu), added the
// sidebar, nav and settings.preset.paper keys and shortened some sidebar texts.
// CREAO-05 added the slides.* keys of the slide deck editor, and its follow-up slides.notKept.
// CREAO-01 replaced the sidebar's inline search with the search dialog: it deleted
// sidebar.clearSearchAria, added sidebar.searchDialogTitle/searchWorkspaces/searchEmpty/searchClose/searching
// and widened sidebar.searchPlaceholder to folders and branches.
// CREAO-03 added the slash menu's composer.slashHeader/slashEmpty, composer.mentionGroup.commands,
// composer.commandSlides/commandWorkflow/commandUnavailable and named / in chat.placeholder.
// CREAO-02 added the + menu's composer.files.* keys and named text files (not code files) in
// composer.attachTooltip and composer.dropFiles.
// CREAO-09 added the narration.* keys of Preview's narration tool, the slash menu's composer.commandNarrate and
// error.spk.summary/next for speech engine (SPK-*) failures.
// CREAO-07 added the Files tool's files.attach/attachHint/attached and the device copy keys
// files.copyHere/copyDoneOne/copyDoneOther/copyNotText/copyFailed.
// CREAO-06 added the @ menu's MCP tool keys composer.mentionKind.mcp and composer.mcpLoading/mcpEmpty/mcpError.
// CREAO-08 added the video.* keys of Preview's video studio and the slash menu's composer.commandVideo.
// CREAO-13 added Preview's studio.exportPng/exportPngFailed/pngInvalidSvg/pngDecodeFailed/pngEncodeFailed and the
// slash menu's composer.commandImage/imageDraftPrompt.
// CREAO-10 added the Schedules tab's task file keys schedules.importFile/importPreview/invalidFile/exportFile,
// the one-time input's schedules.onceInput/onceHint, the editor's schedules.fieldModel/fieldModelConversation
// and schedules.missingReference/missingReferenceSave; its review follow-up added the import reasons
// schedules.fileReason.notJson/notTaskFile/unsupportedVersion/noJob/badTags/badTimeout/badTrigger/badField/invalidJob.
// CREAO-15 added the transcription.* keys of Preview's offline transcription tool, the slash menu's
// composer.commandTranscribe and error.stt.summary/next for transcription (STT-*) failures.
// CREAO-11 added chat.attachmentsLostAtReload and app.tabMemoryFailed for
// what a reload of the same tab brings back.
// CREAO-12 added the Workflows tab's wf.stage.dispatched, wf.useMainDraft, wf.runApproved, wf.runStarted,
// wf.configureGateway, wf.runBusy, wf.runUnsaved, wf.reviewAgain and wf.runNeedsApproval, the slash menu's
// composer.commandWorkflowRun, and said in wf.planApprovedNotice how to run the approved plan.
// CREAO-16 added the Schedules tab's configuration version keys schedules.versions/versionsOf/versionsTitle/
// versionsHint/versionOption/versionCurrent/versionsLoading/versionsFailed/versionTimeout/restoreVersion/
// versionRestored/versionStale and schedules.missingReferenceRestore.
// CREAO-14 added the video studio's FFmpeg export keys video.ffmpegChecking/ffmpegReady/ffmpegExporting/ffmpegFallback
// and error.vid.summary/next for FFmpeg export (VID-*) failures.
// CREAO-17 added the home's video studio card keys home.videoDesc and home.videoAction.
test("[HOTSPOT-I18N-01] the split catalog keeps every key and every text the translator produced before the split", async () => {
  const snapshot = JSON.parse(
    await readFile(path.resolve("tests/data/i18n-catalog-snapshot.json"), "utf8"),
  );
  const [i18n, { en }, { zhCN }, { zhTW }] = await Promise.all([
    bundleAndImport(outDir, "src/core/i18n/index.ts", "i18n-index.mjs"),
    bundleAndImport(outDir, "src/core/i18n/en.ts", "i18n-en.mjs"),
    bundleAndImport(outDir, "src/core/i18n/zh-CN.ts", "i18n-zh-cn.mjs"),
    bundleAndImport(outDir, "src/core/i18n/zh-TW.ts", "i18n-zh-tw.mjs"),
  ]);

  const expectedKeys = Object.keys(snapshot.en).sort();
  for (const [locale, dict] of [["en", en], ["zh-CN", zhCN], ["zh-TW", zhTW]]) {
    assert.deepEqual(Object.keys(dict).sort(), expectedKeys, `${locale} key set`);
    assert.deepEqual(Object.keys(snapshot[locale]).sort(), expectedKeys);
    const t = i18n.createTranslator(locale);
    const translated = Object.fromEntries(expectedKeys.map((key) => [key, t(key)]));
    assert.deepEqual(translated, snapshot[locale], `${locale} text through createTranslator`);
  }

  // A real lookup with parameters still fills placeholders from the split catalog.
  assert.equal(
    i18n.createTranslator("zh-CN")("update.available", { version: "0.1.0" }),
    snapshot["zh-CN"]["update.available"].replace("{version}", "0.1.0"),
  );
});

async function writeCatalogTree(root, files, indexSpreads) {
  const dir = path.join(root, "src/core/i18n/catalog");
  await mkdir(dir, { recursive: true });
  await writeFile(
    path.join(dir, "types.ts"),
    'export type Catalog = Record<string, Record<"en" | "zhCN" | "zhTW", string>>;\n',
  );
  for (const [name, body] of Object.entries(files)) {
    await writeFile(
      path.join(dir, `${name}.ts`),
      `import type { Catalog } from "./types";\n\nexport const ${name}Catalog = ${body} satisfies Catalog;\n`,
    );
  }
  await writeFile(
    path.join(dir, "index.ts"),
    `const CATALOG = {\n${indexSpreads.map((n) => `  ...${n}Catalog,`).join("\n")}\n};\n`,
  );
}

test("[HOTSPOT-I18N-01] check rule 16 rejects a missing language, a misplaced key, a placeholder drift and an unmerged catalog", async () => {
  const good = await mkdtemp(path.join(os.tmpdir(), "noexp-i18n-good-"));
  const bad = await mkdtemp(path.join(os.tmpdir(), "noexp-i18n-bad-"));
  try {
    await writeCatalogTree(
      good,
      { ssh: '{ "ssh.host": { en: "Host {name}", zhCN: "主机 {name}", zhTW: "主機 {name}" } }' },
      ["ssh"],
    );
    const ok = await checkI18nCatalog(good);
    assert.equal(ok.status, "active");
    assert.deepEqual(ok.findings, []);

    await writeCatalogTree(
      bad,
      {
        ssh: '{ "ssh.host": { en: "Host", zhCN: "主机" }, "group.name": { en: "Name", zhCN: "名称", zhTW: "名稱" } }',
        files: '{ "files.open": { en: "Open {path}", zhCN: "打开", zhTW: "開啟 {path}" } }',
        group: '{ "group.title": { en: "Group", zhCN: "群组", zhTW: "" } }',
      },
      ["ssh", "files"],
    );
    const report = await checkI18nCatalog(bad);
    const messages = report.findings.map((f) => `${f.file}: ${f.message}`);
    const expectFinding = (re) =>
      assert.ok(messages.some((m) => re.test(m)), `expected ${re} in ${JSON.stringify(messages, null, 1)}`);
    expectFinding(/catalog\/ssh\.ts: "ssh\.host" has no zhTW text/);
    expectFinding(/catalog\/ssh\.ts: key "group\.name" belongs in the file of its namespace/);
    expectFinding(/catalog\/files\.ts: "files\.open" zhCN placeholders \{\} differ from en \{path\}/);
    expectFinding(/catalog\/group\.ts: catalog\/index\.ts does not merge groupCatalog/);
    expectFinding(/catalog\/group\.ts: "group\.title" has no zhTW text/);
    assert.equal(report.findings.length, 5, JSON.stringify(messages, null, 1));
  } finally {
    await rm(good, { recursive: true, force: true });
    await rm(bad, { recursive: true, force: true });
  }
});

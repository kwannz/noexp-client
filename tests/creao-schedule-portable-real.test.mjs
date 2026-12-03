// CREAO-10: the Schedules tab exports a job as a task file, imports one as a new paused job after a
// preview, refuses a broken file with its reason, and lets Run now carry input for that run only.
// Runs the built app in an isolated headless Chromium against a real `server` process (temporary
// data directory, real SQLite) and the local Responses-protocol test gateway, with real mouse,
// keyboard, file-input and download events.
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { build } from "vite";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { chromiumExecutable, clickButton, clickElement, downloadedFile, startTestChromium, until } from "./helpers/chromium.mjs";

test("[CREAO-10] a task file round-trips through the Schedules tab and Run now adds one-time input", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-creao10-"));
  const gateway = await createGateway();
  let server, client, browser;
  t.after(() => cleanupResources([
    () => browser?.stop(),
    () => client?.close(),
    () => server?.stop(),
    () => gateway.close(),
    // The browser and the server write into this folder until they stop (hooks run in order).
    () => rm(dir, { recursive: true, force: true }),
  ]));
  const distDir = path.join(dir, "dist");
  await build({ logLevel: "silent", build: { outDir: distDir, emptyOutDir: true } });
  server = await startServer({ binary: serverBinary().path, distDir, dataDir: path.join(dir, "appdata"), gatewayPort: gateway.port });
  client = await connect(server, gateway.baseUrl);
  const bound = await client.command("create_conversation", { title: "Release chat", activeModel: BENCH_MODEL });
  const source = await client.command("save_schedule_job", { job: {
    id: "", name: "Nightly notes", prompt: "[[creao10]] Review the release checklist.", skillId: null, roleId: null,
    conversationId: bound.id, model: BENCH_MODEL, trigger: { kind: "cron", expr: "0 9 * * 1-5" }, enabled: true,
    tags: ["release"], runCount: 0, updatedAt: "",
  } });
  const seen = [];
  gateway.on("creao10", (rec) => { seen.push(rec.lastUserText); return { chunks: ["Checked."] }; });

  browser = await startTestChromium(executable, path.join(dir, "chromium"));
  const page = await browser.open("about:blank");
  const errors = [];
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
  await page.call("Runtime.enable");
  await page.call("Page.enable");
  const downloads = path.join(dir, "downloads");
  await mkdir(downloads);
  await page.call("Page.setDownloadBehavior", { behavior: "allow", downloadPath: downloads });
  const { identifier: englishLocale } = await page.call("Page.addScriptToEvaluateOnNewDocument", {
    source: 'localStorage.setItem("noexp-locale","en")',
  });
  await page.call("Page.navigate", { url: server.baseUrl });
  const js = (expression) => page.evaluate(expression);
  const DRAWER = '[role="dialog"]';
  const drawerText = () => js(`document.querySelector(${JSON.stringify(DRAWER)})?.textContent ?? ""`);
  const jobs = () => client.command("list_schedule_jobs");
  const setFile = async (file) => {
    const { root } = await page.call("DOM.getDocument", { depth: -1 });
    const { nodeId } = await page.call("DOM.querySelector", { nodeId: root.nodeId, selector: `${DRAWER} input[type="file"]` });
    assert.ok(nodeId, "The Schedules tab has a task file input");
    await page.call("DOM.setFileInputFiles", { nodeId, files: [file] });
  };

  await clickButton(page, "body", "Toggle Todos and Work Tasks");
  await clickButton(page, DRAWER, "Schedules");
  await until(async () => (await drawerText()).includes("Nightly notes"), "The saved job is listed");

  // Export: the file carries the definition and none of this device's state.
  await clickButton(page, `[data-schedule-id="${source.id}"]`, "Export Nightly notes as a task file");
  const exported = JSON.parse((await downloadedFile(downloads, "Nightly-notes.json")).toString());
  assert.equal(exported.format, "noexp.schedule");
  assert.equal(exported.job.prompt, source.prompt);
  for (const key of ["id", "conversationId", "enabled", "runCount", "nextRunAt"]) assert.ok(!(key in exported.job), key);

  // A broken file is refused with its reason, and nothing opens or is saved.
  const broken = path.join(dir, "broken.json");
  await writeFile(broken, JSON.stringify({ ...exported, version: 7 }));
  await setFile(broken);
  const alertText = () => js(`document.querySelector('${DRAWER} [role="alert"]')?.textContent ?? ""`);
  await until(async () => (await alertText()) ===
    "This is not a task file that can be imported: it was exported by a version of noexp that this one cannot read",
  "The broken file is refused with its reason");
  assert.equal((await jobs()).length, 1);

  // Importing opens a preview; Cancel leaves everything as it was.
  const file = path.join(downloads, "Nightly-notes.json");
  await setFile(file);
  await until(async () => (await drawerText()).includes("Imported from a task file."), "The import opens as a preview");
  assert.equal(await js(`document.querySelector('${DRAWER} [role="switch"][aria-label="Run automatically on this schedule"]').disabled`), true,
    "An imported job cannot be switched on before it is saved");
  await clickButton(page, DRAWER, "Cancel");
  await until(async () => !(await drawerText()).includes("Imported from a task file."), "Cancel closes the preview");
  assert.equal((await jobs()).length, 1);

  // A skill this app does not have is named in the preview, and saving is refused until it is changed.
  const foreign = path.join(dir, "foreign.json");
  await writeFile(foreign, JSON.stringify({ ...exported, job: { ...exported.job, name: "Foreign", skillId: "retired-skill" } }));
  await setFile(foreign);
  await until(async () => (await drawerText()).includes("retired-skill (not available here)"), "The missing skill is named");
  await clickButton(page, DRAWER, "Save Schedule");
  await until(() => js(`document.querySelector('${DRAWER} [role="alert"]')?.textContent.includes("retired-skill is not available here.")`),
    "Saving a job with a missing skill is refused");
  assert.equal((await jobs()).length, 1);
  await clickButton(page, DRAWER, "Cancel");

  // Import again and save: a new, paused job bound to no conversation.
  await setFile(file);
  await until(async () => (await drawerText()).includes("Imported from a task file."), "The import opens again");
  await clickButton(page, DRAWER, "Save Schedule");
  await until(async () => (await jobs()).length === 2, "Saving creates a second job");
  const imported = (await jobs()).find((job) => job.id !== source.id);
  assert.equal(imported.name, "Nightly notes");
  assert.equal(imported.prompt, source.prompt);
  assert.deepEqual(imported.trigger, source.trigger);
  assert.equal(imported.model, BENCH_MODEL);
  assert.equal(imported.enabled, false);
  assert.equal(imported.nextRunAt ?? null, null);
  assert.equal(imported.conversationId ?? null, null);

  // Run now with one-time input: the model gets it, the saved prompt does not, and the box empties.
  const CARD = `[data-schedule-id="${imported.id}"]`;
  await until(() => js(`!!document.querySelector('${CARD}')`), "The imported job is listed");
  await clickElement(page, `${CARD} summary`);
  await clickElement(page, `${CARD} textarea`);
  await page.call("Input.insertText", { text: "Cobalt-042 only" });
  await clickButton(page, CARD, "Run now");
  await until(() => js(`document.querySelector('${CARD} textarea')?.value === ""`), "A completed run uses the input up", 60_000);
  assert.equal(seen.length, 1);
  assert.ok(seen[0].includes("Review the release checklist.") && seen[0].includes("Cobalt-042 only"), seen[0]);
  await until(async () => (await drawerText()).includes("Manual run finished (completed)."), "The run is reported");
  await clickButton(page, CARD, "Run now");
  await until(() => seen.length === 2, "The second run reaches the gateway", 60_000);
  assert.ok(!seen[1].includes("Cobalt-042"), seen[1]);
  await until(async () => (await jobs()).find((job) => job.id === imported.id).runCount === 2, "Both runs are recorded");
  const after = (await jobs()).find((job) => job.id === imported.id);
  assert.equal(after.prompt, source.prompt);
  assert.equal(after.enabled, false);
  assert.ok(after.conversationId && after.conversationId !== bound.id, "The import runs in a conversation of its own");
  assert.equal((await jobs()).find((job) => job.id === source.id).runCount, 0);

  // In Chinese the reason is Chinese too: no parser message or internal English reaches it.
  await page.call("Page.removeScriptToEvaluateOnNewDocument", { identifier: englishLocale });
  await js('localStorage.setItem("noexp-locale","zh-CN")');
  await page.call("Page.reload");
  await clickButton(page, "body", "打开或关闭待办与层级任务");
  await clickButton(page, DRAWER, "定时");
  await until(async () => (await drawerText()).includes("Nightly notes"), "The jobs are listed in Chinese");
  await setFile(broken);
  await until(async () => (await alertText()) === "这个文件不是可导入的任务文件：它由当前版本无法读取的 noexp 版本导出",
    "The version reason is shown in Chinese");
  const notJson = path.join(dir, "not-json.json");
  await writeFile(notJson, "{ name: nightly }");
  await setFile(notJson);
  await until(async () => (await alertText()) === "这个文件不是可导入的任务文件：文件不是有效的 JSON",
    "A parser failure is shown as one translated reason");
  assert.equal((await jobs()).length, 2);
  assert.deepEqual(errors, []);
});

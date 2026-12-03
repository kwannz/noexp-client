// CREAO-16: the Schedules tab lists a job's kept configuration versions, shows a chosen one read-only,
// restores it as the newest version while the switch, linked chat and run count stay, refuses a
// stale history and a version whose skill is gone, and offers Retry when the versions cannot be
// loaded. Runs the built app in an isolated headless Chromium against a real `server` process
// (temporary data directory, real SQLite) and the local Responses-protocol test gateway, with real
// mouse events.
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { build } from "vite";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";
import { chromiumExecutable, clickButton, clickElement, startTestChromium, until } from "./helpers/chromium.mjs";

test("[CREAO-16] configuration versions can be previewed and restored from the Schedules tab", { timeout: 240_000 }, async (t) => {
  const executable = chromiumExecutable();
  if (!executable) return t.skip("Requires a separate test Chromium profile; set NOEXP_TEST_CHROMIUM_BIN");
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-creao16-"));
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
  const first = await client.command("save_schedule_job", { job: {
    id: "", name: "Nightly notes", prompt: "[[creao16]] First draft of the checklist.", skillId: null, roleId: null,
    conversationId: bound.id, model: BENCH_MODEL, trigger: { kind: "interval", secs: 3600 }, enabled: false,
    tags: ["release"], runCount: 0, updatedAt: "",
  } });
  gateway.on("creao16", { chunks: ["Checked."] });
  assert.equal((await client.command("run_schedule_job_now", { jobId: first.id })).status, "completed");
  const ran = (await client.command("list_schedule_jobs")).find((job) => job.id === first.id);
  await client.command("save_schedule_job", { job: { ...ran, prompt: "[[creao16]] Second draft.",
    trigger: { kind: "cron", expr: "0 9 * * 1-5" }, tags: ["later"] } });
  const job = async () => (await client.command("list_schedule_jobs")).find((item) => item.id === first.id);
  const versions = async () => (await client.command("list_schedule_versions", { jobId: first.id })).versions;

  browser = await startTestChromium(executable, path.join(dir, "chromium"));
  const page = await browser.open("about:blank");
  const errors = [];
  page.on("Runtime.exceptionThrown", ({ exceptionDetails }) => errors.push(exceptionDetails.exception?.description ?? exceptionDetails.text));
  await page.call("Runtime.enable");
  await page.call("Page.enable");
  await page.call("Page.addScriptToEvaluateOnNewDocument", { source: 'localStorage.setItem("noexp-locale","en")' });
  await page.call("Page.navigate", { url: server.baseUrl });
  const js = (expression) => page.evaluate(expression);
  const DRAWER = '[role="dialog"]';
  const PANEL = 'section[aria-label="Configuration versions · Nightly notes"]';
  const panelText = () => js(`document.querySelector(${JSON.stringify(PANEL)})?.textContent ?? ""`);
  const restoreDisabled = () => js(`[...document.querySelectorAll('${PANEL} button')].find((b) => b.textContent.trim() === "Restore as the current version")?.disabled`);
  const option = (n) => `${PANEL} [role="option"]:nth-of-type(${n})`;

  await clickButton(page, "body", "Toggle Todos and Work Tasks");
  await clickButton(page, DRAWER, "Schedules");
  await until(async () => (await js(`document.querySelector('${DRAWER}')?.textContent ?? ""`)).includes("Nightly notes"), "The job is listed");

  // Opening shows the current version, which cannot be restored onto itself.
  await clickButton(page, `[data-schedule-id="${first.id}"]`, "Configuration versions of Nightly notes");
  await until(async () => (await panelText()).includes("Second draft."), "The current version is shown");
  assert.ok((await panelText()).includes("The latest 20 configurations are kept."));
  assert.equal(await js(`document.querySelectorAll('${PANEL} [role="option"]').length`), 2);
  assert.equal(await restoreDisabled(), true);

  // Choosing version 1 previews it without saving anything.
  await clickElement(page, option(2));
  await until(async () => (await panelText()).includes("First draft of the checklist."), "Version 1 is previewed");
  assert.ok((await panelText()).includes("every 1h"));
  assert.ok((await panelText()).includes("#release"));
  assert.equal((await job()).prompt, "[[creao16]] Second draft.");

  // Restoring writes it as version 3 and keeps the run count and the linked chat.
  await clickButton(page, PANEL, "Restore as the current version");
  await until(async () => (await panelText()).includes("Version 1 is now the current configuration of Nightly notes."), "The restore is reported");
  const restored = await job();
  assert.equal(restored.prompt, "[[creao16]] First draft of the checklist.");
  assert.deepEqual(restored.trigger, { kind: "interval", secs: 3600 });
  assert.equal(restored.runCount, 1);
  assert.equal(restored.conversationId, bound.id);
  assert.equal(restored.enabled, false);
  assert.deepEqual((await versions()).map((v) => v.revision), [3, 2, 1]);
  await until(() => js(`document.querySelectorAll('${PANEL} [role="option"]').length === 3`), "The list shows version 3");

  // Another window edits the job: restoring from the old list is refused and the list reloads.
  await clickElement(page, option(2));
  await client.command("save_schedule_job", { job: { ...restored, prompt: "[[creao16]] Edited elsewhere." } });
  await clickButton(page, PANEL, "Restore as the current version");
  await until(async () => (await panelText()).includes("This task changed after its versions were loaded"), "The stale history is refused");
  await until(() => js(`document.querySelectorAll('${PANEL} [role="option"]').length === 4`), "The list is reloaded");
  assert.equal((await job()).prompt, "[[creao16]] Edited elsewhere.");

  // A version whose skill no longer exists is named and cannot be restored.
  const { createBlankSkillDraft } = await bundleAndImport(path.join(dir, "modules"), "src/features/skills/skillLogic.ts", "skills.mjs");
  const skill = await client.command("save_skill", { skill: { ...createBlankSkillDraft(), id: "creao16-skill",
    title: "Release skill", systemPrompt: "Check releases." } });
  const withSkill = await client.command("save_schedule_job", { job: { ...(await job()), skillId: skill.id } });
  await client.command("save_schedule_job", { job: { ...withSkill, skillId: null, prompt: "[[creao16]] No skill." } });
  await client.command("delete_skill", { skillId: skill.id });
  await clickButton(page, PANEL, "Close");
  await clickButton(page, `[data-schedule-id="${first.id}"]`, "Configuration versions of Nightly notes");
  await until(async () => (await panelText()).includes("No skill."), "The reopened history is current");
  await clickElement(page, option(2));
  await until(async () => (await panelText()).includes("creao16-skill (not available here)"), "The missing skill is named");
  assert.ok((await panelText()).includes("creao16-skill is not available here, so this version cannot be restored."));
  assert.equal(await restoreDisabled(), true);

  // Close returns to the list without changing anything.
  const before = await versions();
  await clickButton(page, PANEL, "Close");
  await until(async () => !(await panelText()), "Close leaves the versions");
  assert.deepEqual(await versions(), before);

  // The versions cannot be loaded: the reason is shown with Retry.
  client.close();
  client = null;
  await server.stop();
  server = null;
  await clickButton(page, `[data-schedule-id="${first.id}"]`, "Configuration versions of Nightly notes");
  await until(async () => (await panelText()).includes("Configuration versions could not be loaded"), "The load failure is shown");
  assert.ok(await js(`[...document.querySelectorAll('${PANEL} button')].some((b) => b.textContent.trim() === "Retry")`));
  assert.deepEqual(errors, []);
});

import assert from "node:assert/strict";
import { mkdir, mkdtemp, realpath, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { connect } from "../bench/lib/client.mjs";
import { BENCH_MODEL, createGateway } from "../bench/lib/gateway.mjs";
import { startServer } from "../bench/lib/server.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { bundleAndImport } from "./helpers/ssr.mjs";

test("[GW-01] scheduled skills use Terra and keep saved skill metadata and workspace bindings", async (t) => {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-scheduled-skill-"));
  const gateway = await createGateway();
  let server, client;
  t.after(async () => {
    client?.close();
    await server?.stop();
    await gateway.close();
    await rm(dir, { recursive: true, force: true });
  });
  const distDir = path.join(dir, "dist");
  const documents = path.join(dir, "documents");
  await mkdir(distDir);
  await mkdir(documents);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Local HTTP shell</title>");
  const binary = serverBinary().path;
  const options = { binary, distDir, dataDir: path.join(dir, "app"), gatewayPort: gateway.port,
    extraEnv: { NOEXP_WORKSPACE_DOCUMENTS_DIR: documents } };
  const modules = path.join(dir, "modules");
  const { createBlankSkillDraft } = await bundleAndImport(modules, "src/features/skills/skillLogic.ts", "skills.mjs");
  const { createBlankScheduleJob, createScheduleFromRequest, exportScheduleDefinition, importScheduleDefinition,
    listReusableRequests } = await bundleAndImport(modules, "src/features/schedules/scheduleLogic.ts", "jobs.mjs");
  const newSkill = (id) => ({ ...createBlankSkillDraft(), id, title: id, systemPrompt: `Instruction from ${id}.` });
  const newJob = (skill) => ({ ...createBlankScheduleJob(), id: `job-${skill.id}`, name: skill.title,
    skillId: skill.id, prompt: `[[${skill.id}]] Resolve the scheduled request.` });

  server = await startServer(options);
  client = await connect(server, gateway.baseUrl);
  const historic = await client.command("save_skill", { skill: { ...newSkill("previous-skill"), defaultModel: "retired-skill-model" } });
  await client.command("save_schedule_job", { job: newJob(historic) });
  client.close();
  await server.stop();
  server = await startServer(options);
  client = await connect(server, gateway.baseUrl);
  const fresh = await client.command("save_skill", { skill: newSkill("fresh-skill") });
  const [imported] = await client.command("import_skills", { skills: [{ ...newSkill("imported-skill"), defaultModel: "imported-model-label" }] });
  assert.equal(fresh.defaultModel, "");
  assert.equal(imported.defaultModel, "imported-model-label");
  assert.equal(historic.defaultModel, "retired-skill-model");
  for (const skill of [fresh, imported]) await client.command("save_schedule_job", { job: newJob(skill) });

  await t.test("saving a job model the synced directory cannot vouch for returns HTTP 400 and preserves existing settings", async () => {
    const valid = await client.command("save_schedule_job", { job: { ...newJob(fresh), id: "explicit-terra", model: ` ${BENCH_MODEL} ` } });
    assert.equal(valid.model, BENCH_MODEL);
    for (const id of [valid.id, "new-unsupported-job"]) {
      const rejected = await client.commandRaw("save_schedule_job", { job: {
        ...valid, id, name: "Invalid update", model: "retired-job-model",
      } });
      assert.equal(rejected.status, 400);
      // GW-MODELS: with no directory synced, only the default model can be vouched for.
      assert.equal(rejected.json.code, "MDL-001");
      assert.ok(rejected.json.message.includes("retired-job-model"));
    }
    const jobs = await client.command("list_schedule_jobs");
    assert.deepEqual(jobs.find((job) => job.id === valid.id), valid);
    assert.equal(jobs.some((job) => job.id === "new-unsupported-job"), false);
    await client.command("delete_schedule_job", { jobId: valid.id });
  });

  for (const [kind, skill] of [["new skill", fresh], ["imported skill", imported], ["skill and schedule restored after restart", historic]]) {
    await t.test(kind, async () => {
      const reply = `Completed ${skill.id}.`;
      gateway.on(skill.id, { chunks: [reply] });
      const jobId = `job-${skill.id}`;
      const outcome = await client.command("run_schedule_job_now", { jobId });
      assert.equal(outcome.status, "completed");
      const requests = gateway.byTag(skill.id);
      assert.equal(requests.length, 1);
      assert.equal(requests[0].model, BENCH_MODEL);
      assert.ok(requests[0].lastUserText.includes(skill.systemPrompt));
      const [record] = await client.command("list_schedule_runs", { jobId });
      assert.equal(record.runId, outcome.runId);
      const job = (await client.command("list_schedule_jobs")).find((item) => item.id === jobId);
      const tree = await client.command("get_conversation_tree", { conversationId: job.conversationId });
      assert.equal(tree.conversation.activeModel, BENCH_MODEL);
      assert.equal(tree.activePath.at(-1)?.content, reply);
      const storedSkill = (await client.command("export_skills")).find((entry) => entry.id === skill.id);
      assert.equal(storedSkill.defaultModel, skill.defaultModel);
    });
  }

  await t.test("a task bound to a conversation keeps that workspace and its related chat", async () => {
    const parent = await client.command("create_conversation", { title: "Bound schedule" });
    const workspace = path.join(dir, "existing-project");
    await mkdir(workspace);
    const bound = await client.command("bind_workspace", { conversationId: parent.id, workspaceRoot: workspace });
    assert.equal(bound.workspaceRoot, await realpath(workspace));
    const side = await client.command("fork_conversation", { conversationId: parent.id });
    const job = await client.command("save_schedule_job", { job: { ...newJob(historic), id: "bound-task",
      conversationId: parent.id, prompt: "[[bound-schedule]] Stay in the scheduled chat." } });
    gateway.on("bound-schedule", { chunks: ["Bound task completed."] });
    const run = await client.command("run_schedule_job_now", { jobId: job.id });
    assert.equal(run.status, "completed");
    const jobs = await client.command("list_schedule_jobs");
    assert.equal(jobs.find((entry) => entry.id === job.id).conversationId, parent.id);
    const tree = await client.command("get_conversation_tree", { conversationId: parent.id });
    const child = await client.command("get_conversation_tree", { conversationId: side.id });
    assert.equal(tree.activePath.at(-1)?.content, "Bound task completed.");
    assert.equal(tree.conversation.workspaceRoot, bound.workspaceRoot);
    assert.equal(child.conversation.workspaceRoot, bound.workspaceRoot);
    assert.equal(child.conversation.parentConversationId, parent.id);
    assert.equal(child.activePath.length, 0);
  });

  await t.test("[CREAO-04] a request reused from a conversation saves paused and Run now answers it in that conversation", async () => {
    const conversation = await client.command("create_conversation", { title: "Delivery check" });
    gateway.on("reuse-first", { chunks: ["First answer."] });
    const { started } = await client.send(conversation.id, "[[reuse-first]] List the failing checks.");
    assert.ok(started && await client.waitTerminal(started.runId, 30_000));
    const tree = await client.command("get_conversation_tree", { conversationId: conversation.id });
    const [request] = listReusableRequests(tree, conversation.id);
    assert.equal(request.content, "[[reuse-first]] List the failing checks.");
    const draft = createScheduleFromRequest(tree.conversation, request);
    const saved = await client.command("save_schedule_job", { job: draft });
    assert.equal(saved.enabled, false);
    assert.equal(saved.conversationId, conversation.id);
    assert.equal(saved.model, tree.conversation.activeModel);
    const before = gateway.byTag("reuse-first").length;
    const run = await client.command("run_schedule_job_now", { jobId: saved.id });
    assert.equal(run.status, "completed");
    const requests = gateway.byTag("reuse-first");
    assert.equal(requests.length, before + 1);
    assert.ok(requests.at(-1).lastUserText.includes("List the failing checks."));
    const after = await client.command("get_conversation_tree", { conversationId: conversation.id });
    assert.equal(after.activePath.at(-1)?.content, "First answer.");
    assert.ok(after.activePath.length > tree.activePath.length);
    const stored = (await client.command("list_schedule_jobs")).find((job) => job.id === saved.id);
    assert.equal(stored.enabled, false, "Run now does not switch automatic runs on");
    assert.equal(stored.runCount, 1);
  });
  await t.test("[CREAO-10] an imported task saves paused in its own chat and Run now adds one-time input once", async () => {
    const bound = await client.command("create_conversation", { title: "Source chat" });
    const source = await client.command("save_schedule_job", { job: { ...createBlankScheduleJob(), name: "Portable notes",
      prompt: "[[portable]] Review the release checklist.", model: BENCH_MODEL, conversationId: bound.id } });
    const draft = importScheduleDefinition(exportScheduleDefinition(source));
    const saved = await client.command("save_schedule_job", { job: draft });
    assert.notEqual(saved.id, source.id);
    assert.equal(saved.enabled, false);
    assert.equal(saved.nextRunAt, null);
    assert.equal(saved.conversationId, null);
    gateway.on("portable", { chunks: ["Portable done."] });
    for (const input of ["  Cobalt-042 only  ", undefined]) {
      const run = await client.command("run_schedule_job_now", input === undefined ? { jobId: saved.id } : { jobId: saved.id, input });
      assert.equal(run.status, "completed");
    }
    const [withInput, without] = gateway.byTag("portable");
    assert.ok(withInput.lastUserText.includes("Review the release checklist."));
    assert.ok(withInput.lastUserText.includes("Cobalt-042 only"));
    assert.ok(!without.lastUserText.includes("Cobalt-042"));
    const stored = (await client.command("list_schedule_jobs")).find((job) => job.id === saved.id);
    assert.equal(stored.prompt, source.prompt, "the input never changes the saved prompt");
    assert.equal(stored.enabled, false);
    assert.equal(stored.runCount, 2);
    assert.ok(stored.conversationId && stored.conversationId !== bound.id, "the import runs in a chat of its own");
    const sourceAfter = (await client.command("list_schedule_jobs")).find((job) => job.id === source.id);
    assert.equal(sourceAfter.runCount, 0);
  });
});

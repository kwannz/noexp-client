// 职责：验证工作流快照与真实后台事件、审批和计划变更响应交错时的状态及返回值。
// 边界与依赖：加载生产 Zustand 与 HTTP/SSE 传输，连接真实 server、SQLite 和 pi；只延迟真实响应。
// 核心不变量：旧响应不得覆盖新状态，其他会话与未见旧任务保留，失败可见且不会冒充成功。
import assert from "node:assert/strict";
import { mkdir, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { startGroup } from "../bench/lib/group.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { cleanupResources } from "./helpers/cleanup.mjs";
import { until } from "./helpers/chromium.mjs";
import { bundleHarness } from "./helpers/ssr.mjs";

const deferred = () => {
  let resolve;
  const promise = new Promise((done) => { resolve = done; });
  return { promise, resolve };
};

async function waitForWorkflowRun(client, conversationId) {
  const started = await until(() => client.events.find((event) => event.event === "run:phase"
    && event.payload.conversationId === conversationId), "the actual workflow run starts");
  assert.ok(await client.waitTerminal(started.payload.runId, 10_000));
}

async function withWorkflow(run) {
  const dir = await mkdtemp(path.join(tmpdir(), "noexp-workflow-snapshots-"));
  const bundleDir = await mkdtemp(path.resolve(".test-cache-workflow-snapshots-"));
  const distDir = path.join(dir, "dist");
  await mkdir(distDir);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Workflow snapshots</title>");
  const originalFetch = globalThis.fetch;
  const previousWindow = globalThis.window;
  let group, unsubscribe, bodyError;
  const gates = [];
  const releases = [];
  const logRequests = [];
  const refused = new Set();
  const connected = deferred();
  try {
    group = await startGroup({ tmpRoot: dir, distDir, binary: serverBinary().path }, "snapshots");
    const { client, server } = group;
    globalThis.window = Object.assign(new EventTarget(), { location: { href: `${server.baseUrl}/` }, history: { replaceState() {} } });
    globalThis.fetch = async (input, init = {}) => {
      const body = typeof init.body === "string" ? JSON.parse(init.body) : null;
      const owner = body?.args?.conversationId ?? body?.args?.state?.conversationId;
      const index = gates.findIndex((gate) => gate.cmd === body?.cmd && (!gate.owner || gate.owner === owner));
      const gate = index < 0 ? null : gates.splice(index, 1)[0];
      const origin = refused.has(body?.cmd) ? "http://elsewhere.invalid" : server.baseUrl;
      const url = new URL(input, server.baseUrl);
      const request = originalFetch(url, { ...init, headers: { ...init.headers, origin, cookie: client.cookie } });
      if (body?.cmd === "report_client_log") logRequests.push(request);
      const response = await request;
      if (url.pathname === "/api/events") connected.resolve();
      if (gate) {
        gate.captured.resolve({ status: response.status, body: await response.clone().json() });
        await gate.released.promise;
      }
      return response;
    };
    const ui = await bundleHarness(bundleDir, "workflow", ['export { useWorkflowStore } from "@/features/workflows/store";']);
    const store = ui.useWorkflowStore;
    const hold = (cmd, owner) => {
      const captured = deferred(), released = deferred();
      const gate = { cmd, owner, captured, released };
      gates.push(gate);
      releases.push(() => released.resolve());
      return { captured: captured.promise, release: () => released.resolve() };
    };
    const makePlan = async (title) => {
      const conversation = await client.command("create_conversation", { title, skillId: null });
      const state = await client.command("save_workflow_plan", { state: {
        conversationId: conversation.id, stage: "plan", summary: title,
        steps: [{ id: "step", title: "Inspect actual state", done: false, verifyCmd: null }],
        groundingWarnings: [], readFiles: [], verifiedCommands: [], updatedAt: "",
      } });
      return state;
    };
    await run({ ...group, store, hold, refused, makePlan, async subscribe() {
      unsubscribe = await store.getState().subscribeBackgroundJobs();
      await connected.promise;
    } });
  } catch (error) {
    bodyError = error;
  } finally {
    unsubscribe?.();
    for (const release of releases) release();
    await new Promise((resolve) => setImmediate(resolve));
    await Promise.allSettled(logRequests);
    globalThis.fetch = originalFetch;
    if (previousWindow === undefined) delete globalThis.window;
    else globalThis.window = previousWindow;
    await cleanupResources([() => group?.stop(), () => rm(bundleDir, { recursive: true, force: true }), () => rm(dir, { recursive: true, force: true })], bodyError);
  }
}

test("[P9-WORKFLOW-RUN-WAIT] a pending approval in another conversation cannot block an approved run", { timeout: 120_000 }, async () => {
  await withWorkflow(async ({ client, gateway, store, hold, makePlan }) => {
    const heldPlan = await makePlan("Held approval");
    const runnable = await makePlan("[[WF_INDEPENDENT]] Independent approved plan");
    await client.command("approve_workflow_plan", { conversationId: runnable.conversationId, expectedUpdatedAt: runnable.updatedAt });
    const approved = await store.getState().refreshWorkflow(runnable.conversationId);
    gateway.on("WF_INDEPENDENT", () => ({ chunks: ["The other conversation completed."] }));
    const delayed = hold("approve_workflow_plan", heldPlan.conversationId);
    const approving = store.getState().approveWorkflowPlan(heldPlan);
    assert.equal((await delayed.captured).status, 200);
    const running = store.getState().runApprovedWorkflow(approved);
    try {
      await until(() => gateway.byTag("WF_INDEPENDENT").length === 1, "the other conversation runs while approval is still held");
      assert.ok(await running);
    } finally {
      delayed.release();
      await approving;
      const result = await running;
      if (result) await waitForWorkflowRun(client, runnable.conversationId);
    }
  });
});

test("[P9-WORKFLOW-RUN-WAIT] a failed pending edit stays visible and cannot authorize a waiting run", { timeout: 120_000 }, async () => {
  await withWorkflow(async ({ client, gateway, store, hold, refused, makePlan }) => {
    const plan = await makePlan("[[WF_REFUSED]] Existing approved plan");
    await client.command("approve_workflow_plan", { conversationId: plan.conversationId, expectedUpdatedAt: plan.updatedAt });
    const approved = await store.getState().refreshWorkflow(plan.conversationId);
    gateway.on("WF_REFUSED", () => ({ chunks: ["This must require a successful edit."] }));
    refused.add("save_workflow_plan");
    const delayed = hold("save_workflow_plan", plan.conversationId);
    const saving = store.getState().saveWorkflowPlan({ ...approved, summary: "[[WF_REFUSED]] Rejected edit" });
    assert.equal((await delayed.captured).status, 403, "the real server rejected the request's Origin");
    refused.clear();
    const current = await store.getState().refreshWorkflow(plan.conversationId);
    const running = store.getState().runApprovedWorkflow(current);
    delayed.release();
    const [saved, run] = await Promise.all([saving, running]);
    if (run) await waitForWorkflowRun(client, plan.conversationId);
    assert.equal(saved, null);
    assert.equal(run, null, "a failed pending edit must abort the waiting command");
    assert.equal(store.getState().error?.httpStatus, 403);
    assert.equal(gateway.byTag("WF_REFUSED").length, 0);
  });
});

test("[P9-WORKFLOW-RUN-WAIT] repeated commands during one real pending approval dispatch only one run", { timeout: 120_000 }, async () => {
  await withWorkflow(async ({ client, gateway, store, hold, makePlan }) => {
    const plan = await makePlan("[[WF_ONCE]] One approved run");
    gateway.on("WF_ONCE", () => ({ chunks: ["The approved plan ran once."] }));
    const delayed = hold("approve_workflow_plan", plan.conversationId);
    const approving = store.getState().approveWorkflowPlan(plan);
    assert.equal((await delayed.captured).status, 200);
    const approved = await store.getState().refreshWorkflow(plan.conversationId);
    const first = store.getState().runApprovedWorkflow(approved);
    const second = store.getState().runApprovedWorkflow(approved);
    delayed.release();
    await approving;
    const results = await Promise.all([first, second]);
    assert.equal(results.filter((result) => result !== null).length, 1);
    await waitForWorkflowRun(client, plan.conversationId);
    assert.equal(gateway.byTag("WF_ONCE").length, 1);
    assert.ok(store.getState().error, "the duplicate command reports the real backend refusal");
  });
});

test("[P9-WORKFLOW-RUN-WAIT] a waiting run keeps the approved revision it was requested for", { timeout: 120_000 }, async () => {
  await withWorkflow(async ({ client, gateway, store, hold, makePlan }) => {
    const plan = await makePlan("[[WF_REQUESTED_A]] Requested plan A");
    gateway.on("WF_REQUESTED_A", () => ({ chunks: ["Plan A ran."] }));
    gateway.on("WF_REPLACED_B", () => ({ chunks: ["Plan B must require its own run request."] }));
    const delayed = hold("approve_workflow_plan", plan.conversationId);
    const approving = store.getState().approveWorkflowPlan(plan);
    assert.equal((await delayed.captured).status, 200);
    const approvedA = await store.getState().refreshWorkflow(plan.conversationId);
    assert.equal(approvedA.stage, "execute");
    const runningA = store.getState().runApprovedWorkflow(approvedA);
    let run;
    try {
      const savedB = await client.command("save_workflow_plan", { state: {
        ...approvedA, summary: "[[WF_REPLACED_B]] Different plan B",
      } });
      assert.equal(savedB.stage, "awaiting_approval");
      const approvedB = await client.command("approve_workflow_plan", {
        conversationId: plan.conversationId, expectedUpdatedAt: savedB.updatedAt,
      });
      assert.equal(approvedB.stage, "execute");
      assert.notEqual(approvedB.updatedAt, approvedA.updatedAt);
    } finally {
      delayed.release();
      await approving;
      run = await runningA;
      if (run) await waitForWorkflowRun(client, plan.conversationId);
    }
    assert.equal(gateway.byTag("WF_REPLACED_B").length, 0, "Run(A) must not execute the subsequently approved plan B");
    assert.equal(gateway.byTag("WF_REQUESTED_A").length, 0);
    assert.equal(run, null);
    assert.match(store.getState().error?.message ?? "", /Review the current plan and approve it/);
    assert.equal((await client.command("get_workflow_state", { conversationId: plan.conversationId })).stage, "execute");
    const currentB = await store.getState().refreshWorkflow(plan.conversationId);
    assert.equal(currentB.summary, "[[WF_REPLACED_B]] Different plan B");
    assert.ok(await store.getState().runApprovedWorkflow(currentB), "an explicit request for approved B is allowed");
    await waitForWorkflowRun(client, plan.conversationId);
    assert.equal(gateway.byTag("WF_REPLACED_B").length, 1);
    assert.equal(gateway.byTag("WF_REQUESTED_A").length, 0);
  });
});

test("[P9-WORKFLOW-SNAPSHOT] a delayed task snapshot cannot revive a completed pi run or lose unseen and new tasks", { timeout: 120_000 }, async () => {
  await withWorkflow(async ({ client, gateway, store, hold, refused, makePlan, subscribe }) => {
    const older = await makePlan("Older unseen task");
    const conversation = await client.command("create_conversation", { title: "Real pi run", skillId: null });
    const finish = deferred();
    gateway.on("BG_SNAPSHOT", () => ({ chunks: ["Running.", " Finished."], pauseBeforeChunk: { index: 1, resume: finish.promise } }));
    await subscribe();
    const sent = await client.send(conversation.id, "[[BG_SNAPSHOT]] inspect the task snapshot");
    assert.ok(sent.started);
    const runId = sent.started.runId;
    await until(() => store.getState().backgroundJobs.some((job) => job.runId === runId && job.status === "running"), "the actual running event must reach the production store");
    assert.ok(!store.getState().backgroundJobs.some((job) => job.conversationId === older.conversationId));
    const old = hold("list_background_tasks");
    const loading = store.getState().refreshBackgroundJobs();
    const captured = await old.captured;
    assert.ok(captured.body.some((job) => job.runId === runId && job.status === "running"));
    assert.ok(captured.body.some((job) => job.conversationId === older.conversationId));
    finish.resolve();
    assert.ok(await client.waitTerminal(runId, 10_000));
    await until(() => store.getState().backgroundJobs.some((job) => job.runId === runId && job.status === "completed"), "the terminal event must land before the old snapshot");
    const newer = await makePlan("New live task");
    await until(() => store.getState().backgroundJobs.some((job) => job.conversationId === newer.conversationId), "a different conversation's new task must arrive");
    old.release();
    const returned = await loading;
    assert.equal(returned.find((job) => job.runId === runId)?.status, "completed", "the returned snapshot must not revive the run");
    for (const id of [older.conversationId, newer.conversationId]) assert.ok(store.getState().backgroundJobs.some((job) => job.conversationId === id));
    assert.equal(store.getState().backgroundJobs.find((job) => job.runId === runId)?.status, "completed");

    const refresh = hold("list_background_tasks");
    const failing = store.getState().refreshBackgroundJobs();
    await refresh.captured;
    await client.command("advance_workflow_stage", { conversationId: older.conversationId, stage: "cancelled" });
    await until(() => store.getState().backgroundJobs.some((job) => job.conversationId === older.conversationId && job.status === "cancelled"), "actual cancellation must update the store");
    refused.add("list_background_tasks");
    refresh.release();
    await failing;
    assert.ok(store.getState().error, "a failed replacement read stays visible");
    assert.equal(store.getState().backgroundJobs.find((job) => job.conversationId === older.conversationId)?.status, "cancelled");
    const staleFailure = hold("list_background_tasks");
    const failedOld = store.getState().refreshBackgroundJobs();
    assert.equal((await staleFailure.captured).status, 403);
    refused.clear();
    const authoritative = await store.getState().refreshBackgroundJobs();
    staleFailure.release();
    assert.deepEqual(await failedOld, authoritative, "a superseded failure returns the newer authoritative tasks");
    assert.equal(store.getState().error, null);
  });
});

test("[P9-WORKFLOW-SNAPSHOT] workflow reads follow accepted changes and newer results while preserving other conversations", { timeout: 120_000 }, async () => {
  await withWorkflow(async ({ client, store, hold, refused, makePlan, subscribe }) => {
    const initial = await makePlan("[[WF_SNAPSHOT]] workflow A");
    const other = await makePlan("workflow B");
    const id = initial.conversationId;
    const current = () => store.getState().workflowByConversation[id];
    await store.getState().refreshWorkflow(id);
    const old = hold("get_workflow_state", id);
    const reading = store.getState().refreshWorkflow(id);
    assert.equal((await old.captured).body.stage, "awaiting_approval");
    await store.getState().refreshWorkflow(other.conversationId);
    const approved = await store.getState().approveWorkflowPlan(current());
    assert.equal(approved.stage, "execute");
    old.release();
    assert.equal((await reading).stage, "execute", "an older read must return the approved plan, not merely avoid writing stale state");
    assert.equal(current().stage, "execute");
    assert.equal(store.getState().workflowByConversation[other.conversationId].stage, "awaiting_approval");

    await subscribe();
    const beforeCancellation = hold("get_workflow_state", id);
    const outdated = store.getState().refreshWorkflow(id);
    assert.equal((await beforeCancellation.captured).body.stage, "execute");
    await client.command("advance_workflow_stage", { conversationId: id, stage: "cancelled" });
    await until(() => store.getState().backgroundJobs.some((job) => job.conversationId === id && job.status === "cancelled"), "the real workflow event must precede its stale read");
    beforeCancellation.release();
    assert.equal((await outdated).stage, "cancelled");

    refused.add("get_workflow_state");
    const delayedFailure = hold("get_workflow_state", id);
    const failing = store.getState().refreshWorkflow(id);
    assert.equal((await delayedFailure.captured).status, 403);
    refused.clear();
    const latest = await store.getState().refreshWorkflow(id);
    delayedFailure.release();
    assert.deepEqual(await failing, latest);
    assert.equal(store.getState().error, null, "an obsolete read failure cannot replace a newer success");
    refused.add("get_workflow_state");
    assert.equal(await store.getState().refreshWorkflow(id), null);
    assert.ok(store.getState().error, "a current failure remains visible");
    assert.equal(current().stage, "cancelled", "a failed read retains known workflow state");
    refused.clear();

    const staleSuccess = hold("get_workflow_state", id);
    const older = store.getState().refreshWorkflow(id);
    assert.equal((await staleSuccess.captured).status, 200);
    refused.add("get_workflow_state");
    assert.equal(await store.getState().refreshWorkflow(id), null);
    const latestError = store.getState().error;
    staleSuccess.release();
    assert.equal(await older, null, "a stale success cannot bypass a newer failed authoritative read");
    assert.equal(store.getState().error, latestError);
    refused.clear();

    refused.add("save_workflow_plan");
    const staleMutationError = hold("save_workflow_plan", id);
    const rejected = store.getState().saveWorkflowPlan(current());
    assert.equal((await staleMutationError.captured).status, 403);
    refused.clear();
    const newest = await store.getState().refreshWorkflow(id);
    staleMutationError.release();
    assert.equal(await rejected, null, "a rejected mutation still reports failure to its caller");
    assert.deepEqual(current(), newest);
    assert.equal(store.getState().error, null, "an old mutation error cannot replace a newer successful read");
    refused.add("save_workflow_plan");
    assert.equal(await store.getState().saveWorkflowPlan(current()), null);
    assert.ok(store.getState().error, "the latest rejected mutation remains visible");
    assert.equal(current().stage, "cancelled");
    refused.clear();
  });
});

test("[P9-WORKFLOW-SNAPSHOT] every workflow mutation returns the current plan after its response is superseded", { timeout: 120_000 }, async (t) => {
  await withWorkflow(async ({ client, gateway, store, hold, makePlan }) => {
    const initial = await makePlan("[[WF_SNAPSHOT]] workflow A");
    const other = await makePlan("workflow B");
    const id = initial.conversationId;
    const current = () => store.getState().workflowByConversation[id];
    await store.getState().refreshWorkflow(other.conversationId);
    const operations = [
      ["save_workflow_plan", () => store.getState().saveWorkflowPlan({ ...current(), summary: "[[WF_SNAPSHOT]] Saved newer plan" })],
      ["approve_workflow_plan", () => store.getState().approveWorkflowPlan(current())],
      ["advance_workflow_stage", () => store.getState().advanceWorkflowStage(id, "verify")],
      ["run_approved_workflow", () => store.getState().runApprovedWorkflow(current())],
    ];
    for (const [command, invoke] of operations) {
      await t.test(command, async () => {
        await client.command("advance_workflow_stage", { conversationId: id, stage: "awaiting_approval" });
        const plan = await store.getState().refreshWorkflow(id);
        if (command !== "approve_workflow_plan") {
          await client.command("approve_workflow_plan", { conversationId: id, expectedUpdatedAt: plan.updatedAt });
          await store.getState().refreshWorkflow(id);
        }
        gateway.on("WF_SNAPSHOT", () => ({ chunks: ["Actual workflow finished."] }));
        const delayed = hold(command === "run_approved_workflow" ? "get_workflow_state" : command, id);
        const mutation = invoke();
        const captured = await delayed.captured;
        assert.equal(captured.status, 200, command);
        let runId;
        if (command === "run_approved_workflow") {
          await until(() => gateway.byTag("WF_SNAPSHOT").length === 1, "the approved plan must reach the real pi gateway path");
          runId = client.events.find((event) => event.event === "run:phase" && event.payload.conversationId === id)?.payload.runId;
          assert.ok(runId);
        }
        await client.command("advance_workflow_stage", { conversationId: id, stage: "cancelled" });
        await store.getState().refreshWorkflow(id);
        assert.equal(current().stage, "cancelled");
        delayed.release();
        const result = await mutation;
        assert.equal(result.stage, "cancelled", `${command} must not return its superseded response`);
        assert.equal(current().stage, "cancelled", command);
        assert.equal(store.getState().workflowByConversation[other.conversationId].stage, "awaiting_approval");
        if (runId) {
          assert.ok(await client.waitTerminal(runId, 10_000));
          assert.ok(!client.runEvents(runId).some((event) => event.event === "run:error"), "the actual workflow run must not fail at startup");
        }
      });
    }
  });
});

test("[P9-WORKFLOW-SNAPSHOT] a current task read failure stays visible across independent workflow success", { timeout: 120_000 }, async () => {
  await withWorkflow(async ({ store, refused, makePlan }) => {
    const plan = await makePlan("Independent task and workflow reads");
    refused.add("list_background_tasks");
    const [, workflow] = await Promise.all([
      store.getState().refreshBackgroundJobs(), store.getState().refreshWorkflow(plan.conversationId),
    ]);
    assert.equal(workflow.stage, "awaiting_approval");
    assert.equal(store.getState().error?.httpStatus, 403, "a current task read error must survive the drawer's parallel plan refresh");
    await store.getState().refreshWorkflow(plan.conversationId);
    assert.equal(store.getState().error?.httpStatus, 403, "a different resource cannot clear the unrecovered task read error");
    refused.clear();
    await store.getState().refreshBackgroundJobs();
    assert.equal(store.getState().error, null, "successful task recovery clears its own error");
  });
});

test("[P9-WORKFLOW-SNAPSHOT] a late mutation's new authoritative read reports its own current failure", { timeout: 120_000 }, async () => {
  await withWorkflow(async ({ store, hold, refused, makePlan }) => {
    const plan = await makePlan("Late mutation refresh");
    await store.getState().refreshWorkflow(plan.conversationId);
    const delayedWrite = hold("save_workflow_plan", plan.conversationId);
    const mutation = store.getState().saveWorkflowPlan({ ...plan, summary: "Actually saved newer plan" });
    assert.equal((await delayedWrite.captured).status, 200);
    const delayedRead = hold("get_workflow_state", plan.conversationId);
    const newerRead = store.getState().refreshWorkflow(plan.conversationId);
    assert.equal((await delayedRead.captured).status, 200);
    refused.add("get_workflow_state");
    delayedWrite.release();
    assert.equal(await mutation, null);
    assert.equal(store.getState().error?.httpStatus, 403, "the new authoritative read cannot inherit the old mutation's error ownership");
    delayedRead.release();
    assert.equal(await newerRead, null, "the superseded read cannot return its older successful plan");
    assert.equal(store.getState().error?.httpStatus, 403);
    refused.clear();
    const recovered = await store.getState().refreshWorkflow(plan.conversationId);
    assert.equal(recovered.summary, "Actually saved newer plan");
    assert.equal(store.getState().error, null);
  });
});

test("[P9-WORKFLOW-SNAPSHOT] an obsolete read cannot reuse a completed newer snapshot after a later live change", { timeout: 120_000 }, async (t) => {
  for (const failOldRead of [false, true]) {
    await t.test(failOldRead ? "old failure" : "old success", async () => {
      await withWorkflow(async ({ client, store, hold, refused, makePlan, subscribe }) => {
        const plan = await makePlan("Three overlapping snapshot generations");
        await client.command("approve_workflow_plan", { conversationId: plan.conversationId, expectedUpdatedAt: plan.updatedAt });
        await subscribe();
        const delayed = hold("get_workflow_state", plan.conversationId);
        if (failOldRead) refused.add("get_workflow_state");
        const oldest = store.getState().refreshWorkflow(plan.conversationId);
        assert.equal((await delayed.captured).status, failOldRead ? 403 : 200);
        refused.clear();
        assert.equal((await store.getState().refreshWorkflow(plan.conversationId)).stage, "execute");
        await client.command("advance_workflow_stage", { conversationId: plan.conversationId, stage: "cancelled" });
        await until(() => store.getState().backgroundJobs.some((job) => job.conversationId === plan.conversationId && job.status === "cancelled"), "the live cancellation must follow the newer completed read");
        delayed.release();
        assert.equal((await oldest).stage, "cancelled", "a completed newer promise is no longer authoritative after the cancellation event");
        assert.equal(store.getState().workflowByConversation[plan.conversationId].stage, "cancelled");
        assert.equal(store.getState().error, null, "the old failure must not replace a fresh successful snapshot");
      });
    });
  }
});

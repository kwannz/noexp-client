import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";

import { readAssistant, summariseRun } from "../bench/lib/client.mjs";
import { newConversation, startGroup } from "../bench/lib/group.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";
import { deferCleanup } from "./helpers/cleanup.mjs";

test("a live side fork captures every parent delta already shown, then the parent continues after the child is cancelled", async (t) => {
  const tmpRoot = await mkdtemp(path.join(tmpdir(), "noexp-side-live-"));
  deferCleanup(t, () => rm(tmpRoot, { recursive: true, force: true }));
  await writeFile(path.join(tmpRoot, "index.html"), "<!doctype html><title>Side chat streaming</title>");
  const group = await startGroup({ binary: serverBinary().path, tmpRoot, distDir: tmpRoot }, "side-live");
  const resumeParent = Promise.withResolvers();
  try {
    const parent = await newConversation(group, "Live parent");
    const tail = "Visible before opening the side chat.";
    const future = "Produced after cancelling the side reply.";
    const prefix = [...Array.from({ length: 20 }, (_, i) => `fragment-${i} `), "p".repeat(4096), tail];
    group.gateway.on("SIDE_LIVE_PARENT", {
      chunks: [...prefix, future], pauseBeforeChunk: { index: prefix.length, resume: resumeParent.promise },
    });
    const sent = await group.client.send(parent.id, "[[SIDE_LIVE_PARENT]] Start the parent reply.");
    assert.ok(sent.started);
    const { runId, assistantMessageId } = sent.started;
    const shown = await group.client.waitFor((e) =>
      e.event === "run:delta" && e.payload.runId === runId && e.payload.delta.includes(tail), 15_000);
    assert.ok(shown, "the client must see the last pre-fork parent delta while the gateway is paused");
    const visible = summariseRun(group.client, runId).deltaText;
    assert.equal(visible, prefix.join(""));
    assert.deepEqual(summariseRun(group.client, runId).terminalPhases, []);

    const child = await group.client.command("fork_conversation", { conversationId: parent.id, fromMessageId: assistantMessageId });
    const current = await group.client.command("fork_conversation", { conversationId: parent.id });
    for (const branch of [child, current]) {
      assert.equal(branch.forkMessageId, assistantMessageId);
      const cloned = await readAssistant(group.client, branch.id, branch.contextEndMessageId);
      assert.equal(cloned.content?.endsWith(tail), true, "the side snapshot lost a parent delta already shown to the client");
      assert.equal(cloned.content, visible);
    }

    const childDelta = "Independent side reply in progress.";
    let childInput;
    group.gateway.on("SIDE_LIVE_CHILD", (request) => {
      childInput = request.body.input;
      return { chunks: [childDelta], stallAfter: 1 };
    });
    const sideRun = await group.client.send(child.id, "[[SIDE_LIVE_CHILD]] Start the side reply.");
    assert.ok(sideRun.started);
    const childRunId = sideRun.started.runId;
    assert.ok(await group.client.waitFor((e) =>
      e.event === "run:delta" && e.payload.runId === childRunId && e.payload.delta.includes(childDelta), 15_000));
    const reference = childInput.find((item) => item.role === "user" &&
      item.content?.some((part) => part.type === "input_text" && part.text.includes("<untrusted_history") && part.text.includes(visible)));
    assert.ok(reference, "the live prefix must also reach the real side model request as a reference");
    assert.ok(!JSON.stringify(childInput).includes(future));
    assert.equal(await group.client.command("cancel_run", { runId: childRunId }), true);
    assert.ok(await group.client.waitFor((e) =>
      e.event === "run:phase" && e.payload.runId === childRunId && e.payload.phase === "cancelled", 15_000));
    assert.deepEqual(summariseRun(group.client, runId).terminalPhases, []);

    resumeParent.resolve();
    assert.ok(await group.client.waitFor((e) =>
      e.event === "run:phase" && e.payload.runId === runId && e.payload.phase === "completed", 15_000));
    const finished = await readAssistant(group.client, parent.id, assistantMessageId);
    assert.equal(finished.content, visible + future);
    assert.equal((await readAssistant(group.client, child.id, child.contextEndMessageId)).content, visible);
    const cancelled = await readAssistant(group.client, child.id, sideRun.started.assistantMessageId);
    assert.ok(cancelled.content.includes(childDelta));
    const fromCancelled = await group.client.command("fork_conversation", {
      conversationId: child.id, fromMessageId: sideRun.started.assistantMessageId,
    });
    const cancelledCopy = await readAssistant(group.client, fromCancelled.id, fromCancelled.contextEndMessageId);
    assert.equal(cancelledCopy.content, cancelled.content);
    const originalNode = cancelled.tree.nodes[sideRun.started.assistantMessageId];
    const copiedNode = cancelledCopy.tree.nodes[fromCancelled.contextEndMessageId];
    assert.equal(originalNode.tokenUsage ?? null, null);
    assert.deepEqual(copiedNode.tokenUsage ?? null, originalNode.tokenUsage ?? null);
    assert.equal(copiedNode.reasoningDurationMs, originalNode.reasoningDurationMs);
    assert.deepEqual(summariseRun(group.client, childRunId).terminalPhases, ["cancelled"]);
  } finally {
    resumeParent.resolve();
    await group.stop();
  }
});

test("a live fork includes the visible synthesis of a direct delegation", async (t) => {
  const tmpRoot = await mkdtemp(path.join(tmpdir(), "noexp-side-delegation-"));
  deferCleanup(t, () => rm(tmpRoot, { recursive: true, force: true }));
  await writeFile(path.join(tmpRoot, "index.html"), "<!doctype html><title>Delegation snapshot</title>");
  const group = await startGroup({ binary: serverBinary().path, tmpRoot, distDir: tmpRoot }, "side-direct");
  const release = Promise.withResolvers();
  const tail = "Visible delegated conclusion.";
  const resumeWorker = Promise.withResolvers();
  const reminder = "Include my latest delegated question.";
  let synthesis;
  try {
    const parent = await newConversation(group, "Direct delegation");
    group.gateway.state.captureText = true;
    group.gateway.setDefault((req) => {
      if (req.systemText.includes("Synthesize the completed delegated role cards")) {
        synthesis = req;
        return { chunks: [...Array.from({ length: 20 }, (_, index) => `part-${index} `), "p".repeat(4096), tail, "Later."],
          pauseBeforeChunk: { index: 22, resume: release.promise } };
      }
      if (req.lastUserText.startsWith("Evaluate whether the worker output")) {
        return { chunks: [JSON.stringify({ passed: true, criteria: [], rework: "" })] };
      }
      return {
        chunks: [JSON.stringify({ status: "completed", summary: "A short note.", evidence: [], unverified: [], blockers: [] })],
        pauseBeforeChunk: { index: 0, resume: resumeWorker.promise },
      };
    });
    const { runId, assistantMessageId } = await group.client.command("send_message", {
      req: {
        conversationId: parent.id,
        content: "Delegate this summary.",
        attachments: [],
        enableThinking: false,
        enableBrowser: false,
        directDelegations: [{ roleId: "general", task: "Summarize this note." }],
      },
    });
    assert.ok(await group.client.waitFor((event) =>
      event.event === "run:phase" && event.payload.runId === runId, 15000), "the parent run started");
    await group.client.command("inject_run_message", { conversationId: parent.id, runId, content: reminder });
    resumeWorker.resolve();
    assert.ok(await group.client.waitFor((event) =>
      event.event === "run:delta" && event.payload.runId === runId && event.payload.delta.includes(tail), 15000),
      "the direct-delegation synthesis must be visible before the fork");
    assert.equal(synthesis.lastUserText, reminder);
    const visible = summariseRun(group.client, runId).deltaText;
    const child = await group.client.command("fork_conversation", { conversationId: parent.id, fromMessageId: assistantMessageId });
    const inherited = await readAssistant(group.client, child.id, child.contextEndMessageId);
    assert.ok(inherited.content?.endsWith(tail), "the side chat lost an already visible direct-delegation synthesis");
    assert.equal(inherited.content, visible);
    release.resolve();
    assert.ok(await group.client.waitTerminal(runId, 10000));
    assert.equal((await readAssistant(group.client, child.id, child.contextEndMessageId)).content, visible);
  } finally {
    resumeWorker.resolve();
    release.resolve();
    await group.stop();
  }
});

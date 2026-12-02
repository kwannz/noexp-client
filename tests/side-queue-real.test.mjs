import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { DatabaseSync } from "node:sqlite";

import { readAssistant, summariseRun } from "../bench/lib/client.mjs";
import { newConversation, runTracked, startGroup } from "../bench/lib/group.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";

async function queueGroup(t, name) {
  const tmpRoot = await mkdtemp(path.join(tmpdir(), "noexp-side-queue-"));
  let group;
  t.after(async () => {
    try {
      if (group) await group.stop();
    } finally {
      await rm(tmpRoot, { recursive: true, force: true });
    }
  });
  await writeFile(path.join(tmpRoot, "index.html"), "<!doctype html><title>Side chat queues</title>");
  group = await startGroup({ binary: serverBinary().path, tmpRoot, distDir: tmpRoot }, name);
  return group;
}

test("parent and side interrupts validate both the target run and the queued draft before either stream changes", async (t) => {
  const group = await queueGroup(t, "side-queue");
  const resume = Promise.withResolvers();
  try {
    const parent = await newConversation(group, "Parent with its own queue");
    const child = await group.client.command("fork_conversation", { conversationId: parent.id });
    const open = [];
    for (const [label, conversation] of [["PARENT", parent], ["CHILD", child]]) {
      const startTag = `SIDE_QUEUE_${label}_BEGIN`;
      const followTag = `SIDE_QUEUE_${label}_NEXT`;
      const startedText = `${label} is streaming.`;
      const answer = `${label} received its own queued draft.`;
      group.gateway.on(startTag, {
        chunks: [startedText, " First turn ended."], pauseBeforeChunk: { index: 1, resume: resume.promise },
      });
      const received = [];
      group.gateway.on(followTag, (request) => {
        received.push(request.body.input);
        return { chunks: [answer] };
      });
      const sent = await group.client.send(conversation.id, `[[${startTag}]] Start this reply.`);
      assert.ok(sent.started);
      assert.ok(await group.client.waitFor((e) => e.event === "run:delta" && e.payload.runId === sent.started.runId &&
        e.payload.delta.includes(startedText), 15_000));
      const item = await group.client.command("enqueue_message", {
        conversationId: conversation.id, content: `[[${followTag}]] Deliver only to ${label}.`, attachments: [],
      });
      open.push({ conversation, run: sent.started, item, startedText, answer, received });
    }

    const [p, c] = open;
    const mismatches = [
      { conversationId: c.conversation.id, runId: p.run.runId, content: "Keep this draft in the side chat." },
      { conversationId: c.conversation.id, runId: c.run.runId, content: p.item.content, queuedMessageId: p.item.id },
    ];
    const rejected = [];
    for (const args of mismatches) rejected.push(await group.client.commandRaw("inject_run_message", args));
    assert.deepEqual(rejected.map((response) => response.status >= 400), [true, true],
      "a mismatched run and a mismatched queued draft must each be rejected");
    for (const { conversation, run, item, startedText } of open) {
      const queue = await group.client.command("list_queued_messages", { conversationId: conversation.id });
      assert.deepEqual(queue.items.map((row) => [row.id, row.content, row.status]), [[item.id, item.content, "pending"]]);
      const shown = summariseRun(group.client, run.runId);
      assert.equal(shown.deltaText, startedText);
      assert.deepEqual(shown.terminalPhases, []);
    }

    for (const { conversation, run, item } of open) {
      const delivered = await group.client.command("inject_run_message", {
        conversationId: conversation.id, runId: run.runId, content: "Stale draft from the client.", queuedMessageId: item.id,
      });
      assert.equal(delivered.mode, "queued_into_active_run");
      assert.equal(delivered.runId, run.runId);
    }
    resume.resolve();
    for (const { conversation, run, item, answer, received } of open) {
      assert.ok(await group.client.waitFor((e) =>
        e.event === "run:phase" && e.payload.runId === run.runId && e.payload.phase === "completed", 15_000));
      assert.equal(received.length, 1, "the matching run must consume its saved draft exactly once");
      const wire = JSON.stringify(received[0]);
      assert.ok(wire.includes(item.content));
      assert.ok(!wire.includes("Keep this draft in the side chat."));
      assert.ok(!wire.includes("Stale draft from the client."));
      assert.ok(!wire.includes((conversation.id === parent.id ? c : p).item.content));
      const stored = await readAssistant(group.client, conversation.id, run.assistantMessageId);
      assert.ok(stored.content.endsWith(answer));
      assert.ok(await group.client.waitFor((e) =>
        e.event === "queue:updated" && e.payload.conversationId === conversation.id && e.payload.items.length === 0, 15_000));
      const queue = await group.client.command("list_queued_messages", { conversationId: conversation.id });
      assert.equal(queue.items.length, 0);
    }
  } finally {
    resume.resolve();
  }
});

test("closing a newer branch routes the next unaddressed interrupt to the earlier reply still running", async (t) => {
  const group = await queueGroup(t, "side-older-branch");
  const conversation = await newConversation(group, "Two branches in the same parent");
  const release = Promise.withResolvers();
  try {
    group.gateway.on("SIDE_BRANCH_OLDER", { chunks: ["Older branch visible.", " Older turn ended."],
      pauseBeforeChunk: { index: 1, resume: release.promise } });
    const older = (await group.client.send(conversation.id, "[[SIDE_BRANCH_OLDER]] First branch.")).started;
    assert.ok(older);
    assert.ok(await group.client.waitFor((e) => e.event === "run:delta" && e.payload.runId === older.runId, 15_000));
    group.gateway.on("SIDE_BRANCH_NEWER", { chunks: ["Newer branch completed."] });
    const newer = await runTracked(group, { conversationId: conversation.id, parentId: older.userMessageId,
      tag: "SIDE_BRANCH_NEWER", settleMs: 0 });
    assert.equal(newer.storedContent, "Newer branch completed.");
    group.gateway.on("SIDE_BRANCH_OLDER_NEXT", { chunks: ["The older branch received the draft."] });
    const delivered = await group.client.command("inject_run_message", {
      conversationId: conversation.id, content: "[[SIDE_BRANCH_OLDER_NEXT]] Continue the older reply.",
    });
    assert.equal(delivered.mode, "queued_into_active_run");
    assert.equal(delivered.runId, older.runId);
    release.resolve();
    assert.ok(await group.client.waitFor((e) => e.event === "run:phase" && e.payload.runId === older.runId &&
      e.payload.phase === "completed", 15_000));
    assert.ok((await readAssistant(group.client, conversation.id, older.assistantMessageId)).content
      .endsWith("The older branch received the draft."));
    assert.equal((await readAssistant(group.client, conversation.id, newer.assistantMessageId)).content, newer.storedContent);
  } finally {
    release.resolve();
  }
});

test("cancelling while delivery is unconfirmed keeps the queued draft available for an explicit retry", async (t) => {
  const group = await queueGroup(t, "side-unconfirmed");
  const conversation = await newConversation(group, "Cancel an unconfirmed interrupt");
  const finishFirst = Promise.withResolvers();
  const arrived = Promise.withResolvers();
  const answer = Promise.withResolvers();
  try {
    group.gateway.on("SIDE_UNCONFIRMED_START", { chunks: ["Parent stream active.", " First turn ended."],
      pauseBeforeChunk: { index: 1, resume: finishFirst.promise } });
    group.gateway.on("SIDE_UNCONFIRMED_NEXT", async () => {
      arrived.resolve();
      await answer.promise;
      return { chunks: ["Answer after cancellation."] };
    });
    const run = (await group.client.send(conversation.id, "[[SIDE_UNCONFIRMED_START]] Begin.")).started;
    assert.ok(run);
    assert.ok(await group.client.waitFor((e) => e.event === "run:delta" && e.payload.runId === run.runId, 15_000));
    const item = await group.client.command("enqueue_message", {
      conversationId: conversation.id, content: "[[SIDE_UNCONFIRMED_NEXT]] Keep my draft.", attachments: [],
    });
    const accepted = await group.client.command("inject_run_message", { conversationId: conversation.id,
      runId: run.runId, queuedMessageId: item.id, content: item.content });
    assert.equal(accepted.mode, "queued_into_active_run");
    assert.equal((await group.client.command("list_queued_messages", { conversationId: conversation.id })).items[0].status, "pending");
    finishFirst.resolve();
    await Promise.race([arrived.promise, new Promise((_, reject) => {
      const timer = setTimeout(() => reject(new Error("the real gateway never received the next request")), 15_000);
      timer.unref();
    })]);
    assert.equal(group.gateway.byTag("SIDE_UNCONFIRMED_NEXT")[0].tFirstByte, null,
      "the actual peer has sent no response or acknowledgement");
    assert.equal(await group.client.command("cancel_run", { runId: run.runId }), true);
    assert.ok(await group.client.waitFor((e) => e.event === "run:phase" && e.payload.runId === run.runId &&
      e.payload.phase === "cancelled", 15_000));
    const after = await group.client.command("list_queued_messages", { conversationId: conversation.id });
    assert.deepEqual(after.items.map((row) => [row.id, row.content, row.status]), [[item.id, item.content, "pending"]],
      "an unconfirmed interruption must still be present as a retryable draft");
    assert.equal(after.paused, true);
    assert.equal(group.gateway.byTag("SIDE_UNCONFIRMED_NEXT").length, 1);
  } finally {
    finishFirst.resolve();
    answer.resolve();
  }
});

test("a confirmed mid-run user message is in the saved branch and in the next fresh model input", async (t) => {
  const group = await queueGroup(t, "side-confirmed");
  const conversation = await newConversation(group, "Persist a confirmed interrupt");
  const release = Promise.withResolvers();
  const text = "[[SIDE_SAVED_DRAFT]] Remember this user message in this branch history.";
  try {
    group.gateway.on("SIDE_SAVED_START", { chunks: ["Initial stream.", " First turn ended."],
      pauseBeforeChunk: { index: 1, resume: release.promise } });
    group.gateway.on("SIDE_SAVED_DRAFT", { chunks: ["The user message was received."] });
    const run = (await group.client.send(conversation.id, "[[SIDE_SAVED_START]] Start.")).started;
    assert.ok(run);
    assert.ok(await group.client.waitFor((e) => e.event === "run:delta" && e.payload.runId === run.runId, 15_000));
    const item = await group.client.command("enqueue_message", { conversationId: conversation.id, content: text, attachments: [] });
    await group.client.command("inject_run_message", { conversationId: conversation.id, runId: run.runId,
      queuedMessageId: item.id, content: text });
    release.resolve();
    assert.ok(await group.client.waitFor((e) => e.event === "run:phase" && e.payload.runId === run.runId &&
      e.payload.phase === "completed", 15_000));
    const tree = await group.client.command("get_conversation_tree", { conversationId: conversation.id });
    assert.equal(tree.activePath.filter((node) => node.role === "user" && node.content === text).length, 1,
      "confirmed user input must exist once on the actual saved message branch");
    let received;
    group.gateway.on("SIDE_SAVED_CHECK", (request) => {
      received = request.body.input;
      return { chunks: ["Checked later context."] };
    });
    const later = await runTracked(group, { conversationId: conversation.id, tag: "SIDE_SAVED_CHECK", settleMs: 0 });
    assert.equal(later.storedContent, "Checked later context.");
    assert.equal(received.filter((message) => message.role === "user" &&
      message.content?.some((part) => part.type === "input_text" && part.text === text)).length, 1);
  } finally {
    release.resolve();
  }
});

test("a failed SQLite receipt leaves the draft pending and does not repeat the model request", async (t) => {
  const group = await queueGroup(t, "side-receipt-storage");
  const conversation = await newConversation(group, "Receipt transaction failure");
  const release = Promise.withResolvers();
  const text = "[[SIDE_RECEIPT_STORAGE]] Keep this draft when history cannot be recorded.";
  try {
    group.gateway.on("SIDE_RECEIPT_STORAGE_START", { chunks: ["Waiting.", " First turn ended."],
      pauseBeforeChunk: { index: 1, resume: release.promise } });
    group.gateway.on("SIDE_RECEIPT_STORAGE", { chunks: ["The peer acknowledged the request."] });
    const run = (await group.client.send(conversation.id, "[[SIDE_RECEIPT_STORAGE_START]] Start.")).started;
    assert.ok(run);
    assert.ok(await group.client.waitFor((e) => e.event === "run:delta" && e.payload.runId === run.runId, 15_000));
    const item = await group.client.command("enqueue_message", { conversationId: conversation.id, content: text, attachments: [] });
    const db = new DatabaseSync(group.server.dbPath);
    try {
      db.exec(`CREATE TRIGGER side_receipt_storage_error BEFORE INSERT ON message_nodes
        WHEN EXISTS (SELECT 1 FROM queued_messages WHERE id = NEW.id AND status = 'awaiting_confirmation')
        BEGIN SELECT RAISE(ABORT, 'receipt history write failed'); END`);
    } finally {
      db.close();
    }
    await group.client.command("inject_run_message", { conversationId: conversation.id, runId: run.runId,
      queuedMessageId: item.id, content: text });
    release.resolve();
    assert.ok(await group.client.waitFor((e) => e.event === "run:phase" && e.payload.runId === run.runId &&
      e.payload.phase === "failed", 15_000));
    assert.equal(group.gateway.byTag("SIDE_RECEIPT_STORAGE").length, 1, "receipt storage failure must never resend to the gateway");
    const state = await group.client.command("list_queued_messages", { conversationId: conversation.id });
    assert.equal(state.paused, true);
    assert.deepEqual(state.items.map((entry) => [entry.id, entry.status, entry.content]), [[item.id, "pending", text]]);
    const tree = await group.client.command("get_conversation_tree", { conversationId: conversation.id });
    assert.ok(!Object.values(tree.nodes).some((node) => node.id === item.id));
    assert.ok(summariseRun(group.client, run.runId).terminalErrors.some((e) => e.message.includes("receipt history write failed")));
  } finally {
    release.resolve();
  }
});

test("confirmed inserts keep their send order and preserve the selected sibling and shared parent", async (t) => {
  const group = await queueGroup(t, "side-receipt-branches");
  const conversation = await newConversation(group, "Switch branches during a pending receipt");
  const release = Promise.withResolvers();
  try {
    group.gateway.on("SIDE_RECEIPT_LEFT", { chunks: ["Left branch live.", " Left first turn ended."],
      pauseBeforeChunk: { index: 1, resume: release.promise } });
    const left = (await group.client.send(conversation.id, "[[SIDE_RECEIPT_LEFT]] Start left.")).started;
    assert.ok(left);
    assert.ok(await group.client.waitFor((e) => e.event === "run:delta" && e.payload.runId === left.runId, 15_000));
    group.gateway.on("SIDE_RECEIPT_RIGHT", { chunks: ["Right sibling stays selected."] });
    const right = await runTracked(group, { conversationId: conversation.id, parentId: left.userMessageId,
      tag: "SIDE_RECEIPT_RIGHT", settleMs: 0 });
    assert.equal(right.storedContent, "Right sibling stays selected.");
    const before = await group.client.command("get_conversation_tree", { conversationId: conversation.id });
    const rightPath = before.activePath.map((node) => node.id);
    const root = before.nodes[left.userMessageId];
    assert.equal(rightPath.at(-1), right.assistantMessageId);
    const texts = ["[[SIDE_RECEIPT_INPUT_A]] First enqueued.", "[[SIDE_RECEIPT_INPUT_B]] Second enqueued."];
    const items = [];
    for (const content of texts) {
      items.push(await group.client.command("enqueue_message", { conversationId: conversation.id, content, attachments: [] }));
    }
    const [a, b] = items;
    for (const item of [b, a]) {
      await group.client.command("inject_run_message", { conversationId: conversation.id, runId: left.runId,
        queuedMessageId: item.id, content: item.content });
    }
    let seen;
    group.gateway.on("SIDE_RECEIPT_INPUT_A", (request) => {
      seen = request.body.input;
      return { chunks: ["Left branch received both drafts."] };
    });
    release.resolve();
    assert.ok(await group.client.waitFor((e) => e.event === "run:phase" && e.payload.runId === left.runId &&
      e.payload.phase === "completed", 15_000));
    const delivered = seen.filter((msg) => msg.role === "user").flatMap((msg) =>
      msg.content.filter((part) => part.type === "input_text" && texts.includes(part.text)).map((part) => part.text));
    assert.deepEqual(delivered, [b.content, a.content]);
    const settled = await group.client.command("get_conversation_tree", { conversationId: conversation.id });
    assert.deepEqual(settled.activePath.map((node) => node.id), rightPath);
    assert.equal(settled.nodes[root.id].activeChildId, root.activeChildId);
    assert.deepEqual(settled.nodes[root.id].childrenIds, root.childrenIds.map((id) => id === left.assistantMessageId ? b.id : id));
    assert.equal(settled.nodes[b.id].parentId, root.id);
    assert.equal(settled.nodes[a.id].parentId, b.id);
    assert.equal(settled.nodes[left.assistantMessageId].parentId, a.id);
    assert.ok(settled.nodes[left.assistantMessageId].content.endsWith("Left branch received both drafts."));
    assert.equal(settled.nodes[right.assistantMessageId].content, right.storedContent);
  } finally {
    release.resolve();
  }
});

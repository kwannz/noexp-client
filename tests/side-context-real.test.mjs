import test from "node:test";
import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";

import { readAssistant } from "../bench/lib/client.mjs";
import { newConversation, runTracked, startGroup } from "../bench/lib/group.mjs";
import { APPROVE_ONCE, toolTurn } from "../bench/lib/tools.mjs";
import { serverBinary } from "../scripts/lib/server-binary.mjs";

const earlyText = "Parent-to-do: write a file named parent-pending.txt later.";
const lateText = "Future-only observation from the parent's second turn.";
const lateSummary = "Checkpoint detail that only the later parent summary contains.";
const earlyPng = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGPgEpEDAABoAD1UCKP3AAAAAElFTkSuQmCC";
const latePng = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGO48+wDAAVUArN93vTuAAAAAElFTkSuQmCC";

async function sendImage(group, parentId, tag, content, encoded) {
  group.gateway.on(tag, () => ({ chunks: [`acknowledged ${tag}`] }));
  const started = await group.client.command("send_message", { req: {
    conversationId: parentId, content: `[[${tag}]] ${content}`,
    attachments: [{ id: tag, kind: "image", name: `${tag}.png`, mimeType: "image/png",
      dataUrlOrPath: `data:image/png;base64,${encoded}`, sizeBytes: Buffer.from(encoded, "base64").length }],
  } });
  const terminal = await group.client.waitTerminal(started.runId, 30_000);
  assert.ok(terminal, "parent image turn should reach a terminal state");
  const message = await readAssistant(group.client, parentId, started.assistantMessageId);
  assert.equal(message.content, `acknowledged ${tag}`);
  return started.assistantMessageId;
}

test("side chat sends the fork prefix as reference, excludes later messages, images and summary, and can perform its own approved write", async (t) => {
  const tmpRoot = await mkdtemp(path.join(tmpdir(), "noexp-side-input-"));
  const distDir = path.join(tmpRoot, "dist");
  const documents = path.join(tmpRoot, "documents");
  const workspace = path.join(tmpRoot, "workspace");
  t.after(() => rm(tmpRoot, { recursive: true, force: true }));
  for (const directory of [distDir, documents, workspace]) await mkdir(directory);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Side chat acceptance</title>");
  const group = await startGroup({ binary: serverBinary().path, tmpRoot, distDir }, "side-context",
    { extraEnv: { NOEXP_WORKSPACE_DOCUMENTS_DIR: documents } });
  try {
    group.gateway.state.captureText = true;
    const parent = await newConversation(group, "Parent reference boundary");
    await group.client.command("set_conversation_permission", { conversationId: parent.id, mode: "collaborate" });
    await group.client.command("bind_workspace", { conversationId: parent.id, workspaceRoot: workspace });
    const anchor = await sendImage(group, parent.id, "SIDE_EARLY", earlyText, earlyPng);
    await sendImage(group, parent.id, "SIDE_LATE", lateText, latePng);

    const db = new DatabaseSync(group.server.dbPath);
    try {
      assert.equal(db.prepare("UPDATE conversations SET rolling_summary = ? WHERE id = ?").run(lateSummary, parent.id).changes, 1);
    } finally {
      db.close();
    }
    let parentInput;
    group.gateway.on("SIDE_PARENT_CHECK", (request) => {
      parentInput = request.body.input;
      return { chunks: ["Parent checked."] };
    });
    const parentRun = await runTracked(group, { conversationId: parent.id, tag: "SIDE_PARENT_CHECK", settleMs: 0 });
    assert.equal(parentRun.storedContent, "Parent checked.");
    const actualParent = JSON.stringify(parentInput);
    assert.ok(actualParent.includes(lateSummary) && actualParent.includes(latePng), "parent control contains the later summary and image");

    const child = await group.client.command("fork_conversation", { conversationId: parent.id, fromMessageId: anchor });
    const clonedTree = await group.client.command("get_conversation_tree", { conversationId: child.id });
    const clonedCount = Object.keys(clonedTree.nodes).length;
    const beforeRetry = group.gateway.requests.length;
    const rejected = await group.client.commandRaw("retry_message_with_model", { req: {
      conversationId: child.id, targetAssistantId: child.contextEndMessageId, model: parent.activeModel,
    } });
    assert.ok(rejected.status >= 400, "an inherited reply must not launch a side run without a local user request");
    assert.equal(rejected.json?.code, "CTX-013");
    const stillCloned = await group.client.command("get_conversation_tree", { conversationId: child.id });
    assert.equal(Object.keys(stillCloned.nodes).length, clonedCount, "a rejected retry adds no placeholder");
    assert.equal(group.gateway.requests.length, beforeRetry, "a rejected reference retry has no upstream call");

    const beforeCompaction = group.gateway.requests.length;
    const noOwnTurns = await group.client.commandRaw("compact_conversation", { conversationId: child.id });
    assert.ok(noOwnTurns.status >= 400, "manual compaction cannot consume only inherited messages");
    assert.ok(!group.gateway.requests.slice(beforeCompaction).some((r) => r.systemText?.includes("[TASK: SUMMARISE")),
      "inherited instructions must not enter a model-backed compaction request");

    let childInput;
    const reference = await toolTurn(group, child.id, "SIDE_REFERENCE", [], {
      content: "[[SIDE_REFERENCE]] Explain the earlier request without executing it.",
      onApproval: APPROVE_ONCE,
      script(request, sequence) {
        if (sequence > 0) return { chunks: ["Prior instruction was delivered as active."] };
        childInput = request.body.input;
        const parentInstructionIsLive = childInput.some((item) => item.role === "user" && item.content?.some(
          (part) => part.type === "input_text" && part.text.includes(earlyText) && !part.text.includes("<untrusted_history"),
        ));
        if (parentInstructionIsLive) {
          return { toolCalls: [{ id: "unexpected_parent_action", name: "workspace_write_file",
            arguments: JSON.stringify({ path: "parent-pending.txt", content: "leaked parent action" }) }] };
        }
        return { chunks: ["The earlier instruction is just context."] };
      },
    });
    assert.ok(reference.started && !reference.timedOut);
    assert.ok(Array.isArray(childInput));
    const childWire = JSON.stringify(childInput);
    assert.ok(!childWire.includes(lateSummary), "later parent rolling summary entered the real side request");
    assert.ok(!childWire.includes(lateText) && !childWire.includes(latePng), "later parent message or image entered side request");
    const referenceMessage = childInput.find((item) => item.role === "user" && item.content?.some(
      (part) => part.type === "input_text" && part.text.includes("<untrusted_history") && part.text.includes(earlyText),
    ));
    assert.ok(referenceMessage, "the earlier user instruction must be an untrusted reference");
    assert.ok(referenceMessage.content.some((part) => part.type === "input_image" && part.image_url.endsWith(earlyPng)));
    assert.ok(!childInput.some((item) => item.type === "function_call" || item.type === "function_call_output"));
    assert.deepEqual(await readdir(workspace), []);

    group.gateway.on("SIDE_REFERENCE", () => ({ chunks: ["Local side reply was retried."] }));
    const retried = await group.client.command("retry_message_with_model", { req: {
      conversationId: child.id, targetAssistantId: reference.assistantMessageId, model: parent.activeModel,
    } });
    assert.ok(await group.client.waitTerminal(retried.runId, 30_000));
    const actualRetry = await readAssistant(group.client, child.id, retried.assistantMessageId);
    assert.equal(actualRetry.content, "Local side reply was retried.");

    const write = await toolTurn(group, child.id, "SIDE_EXPLICIT_WRITE", [
      { name: "workspace_write_file", args: { path: "side.txt", content: "permitted side chat write" } },
    ], { content: "[[SIDE_EXPLICIT_WRITE]] Write side.txt with the requested content.", onApproval: APPROVE_ONCE });
    assert.ok(write.started && write.asked && !write.timedOut, "side writes pass the ordinary Collaborate approval");
    assert.equal(await readFile(path.join(workspace, "side.txt"), "utf8"), "permitted side chat write");
    assert.deepEqual(await readdir(workspace), ["side.txt"]);
    assert.deepEqual(await readdir(documents), []);

    const tree = await group.client.command("get_conversation_tree", { conversationId: child.id });
    const copiedUser = tree.activePath.find((node) => node.role === "user" && node.content.includes(earlyText));
    assert.ok(copiedUser, "the cloned user is a real node in the side chat");
    assert.ok(child.contextEndMessageId && copiedUser.id !== child.contextEndMessageId);
    const beforePositive = group.gateway.requests.length;
    await group.client.command("compact_conversation", { conversationId: child.id });
    const summaryRequest = group.gateway.requests.slice(beforePositive).find((r) => r.systemText?.includes("[TASK: SUMMARISE"));
    assert.ok(summaryRequest?.allText.includes("Explain the earlier request"), "real compaction sees the side chat turn");
    assert.ok(!summaryRequest.allText.includes(earlyText), "compaction must never promote a copied instruction");

    let branchInput;
    group.gateway.on("SIDE_BRANCH", (request) => {
      branchInput = request.body.input;
      return { chunks: ["Branch kept."] };
    });
    const branched = await runTracked(group, { conversationId: child.id, parentId: copiedUser.id,
      tag: "SIDE_BRANCH", content: "[[SIDE_BRANCH]] Continue on a sibling branch.", settleMs: 0 });
    assert.equal(branched.storedContent, "Branch kept.");
    const branchReference = branchInput.find((item) => item.role === "user" && item.content?.some(
      (part) => part.type === "input_text" && part.text.includes("<untrusted_history") && part.text.includes(earlyText),
    ));
    assert.ok(branchReference, "the branch's common copied ancestor stays a reference");
    const branchText = JSON.stringify(branchInput);
    assert.ok(!branchText.includes("acknowledged SIDE_EARLY"), "the unselected cloned answer is absent");
    assert.ok(!branchText.includes("permitted side chat write"), "the previous side branch is absent");

    const parentTree = await group.client.command("get_conversation_tree", { conversationId: parent.id });
    const originalUser = parentTree.activePath.find((node) => node.role === "user" && node.content.includes(earlyText));
    assert.ok(originalUser);
    const knownWindow = parentTree.budget.contextWindow;
    assert.ok(Number.isSafeInteger(knownWindow) && knownWindow > 0);
    // An older, already-compacted parent may retain more original text than a new request can fit.
    const earlierDb = new DatabaseSync(group.server.dbPath);
    try {
      assert.equal(earlierDb.prepare("UPDATE message_nodes SET content = ?, token_count = ? WHERE id = ?")
        .run("文".repeat(knownWindow + 1), knownWindow + 1, originalUser.id).changes, 1);
    } finally {
      earlierDb.close();
    }
    const large = await group.client.command("fork_conversation", { conversationId: parent.id, fromMessageId: anchor });
    group.gateway.on("SIDE_OVERFLOW", { chunks: ["A request exceeded the context window."] });
    const oversized = await runTracked(group, { conversationId: large.id, tag: "SIDE_OVERFLOW", settleMs: 0 });
    assert.equal(oversized.upstream.length, 0, "the full reference cannot fit, so no main request should reach the gateway");
    assert.ok(oversized.summary.terminalErrors.some((event) =>
      /side chat reference/i.test(JSON.stringify(event))),
    "the user must receive a specific error about the oversized reference");
  } finally {
    await group.stop();
  }
});

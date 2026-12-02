import test from "node:test";
import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import { mkdir, mkdtemp, readFile, readdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";

import { readAssistant } from "../bench/lib/client.mjs";
import { newConversation, runTracked, startGroup } from "../bench/lib/group.mjs";
import { APPROVE_ONCE, palaceConfig, toolTurn } from "../bench/lib/tools.mjs";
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

test("[SIDE-01] the parent's unfinished plan, conversation grant and pending approval stay reference-only in the side chat", async (t) => {
  const tmpRoot = await mkdtemp(path.join(tmpdir(), "noexp-side-unfinished-"));
  const distDir = path.join(tmpRoot, "dist");
  const documents = path.join(tmpRoot, "documents");
  const workspace = path.join(tmpRoot, "workspace");
  t.after(() => rm(tmpRoot, { recursive: true, force: true }));
  for (const directory of [distDir, documents, workspace]) await mkdir(directory);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Side chat acceptance</title>");
  const group = await startGroup({ binary: serverBinary().path, tmpRoot, distDir }, "side-unfinished",
    { extraEnv: { NOEXP_WORKSPACE_DOCUMENTS_DIR: documents } });
  const openStep = "Parent-open-step-7c41: rewrite parent-plan.txt";
  try {
    const parent = await newConversation(group, "Parent unfinished items");
    await group.client.command("bind_workspace", { conversationId: parent.id, workspaceRoot: workspace });
    await group.client.command("set_conversation_permission", { conversationId: parent.id, mode: "plan" });
    const anchor = await toolTurn(group, parent.id, "UF_ANCHOR", [], {
      content: "[[UF_ANCHOR]] Parent context before planning.", script: () => ({ chunks: ["Context noted."] }) });
    assert.ok(anchor.started && !anchor.timedOut);

    // An approved plan whose only step is still open: the parent's unfinished work.
    const plan = await toolTurn(group, parent.id, "UF_PLAN", [{ name: "submit_plan", args: {
      goal: "Finish the parent work", steps: [{ id: "s1", title: openStep, detail: "Only the parent owns this step.", risk: "low" }],
    } }]);
    assert.ok(plan.started && !plan.timedOut);
    const parentPlan = await group.client.command("approve_workflow_plan", { conversationId: parent.id });
    assert.equal(parentPlan.steps[0].title, openStep);
    assert.equal(parentPlan.steps[0].done, false);
    assert.equal((await group.client.command("get_conversation_tree", { conversationId: parent.id })).conversation.permissionMode, "collaborate");

    // The parent approves file edits for the whole conversation...
    const granted = await toolTurn(group, parent.id, "UF_GRANT", [
      { name: "workspace_write_file", args: { path: "parent-granted.txt", content: "parent grant" } },
    ], { onApproval: () => ({ approved: true, decision: { decision: "approve_for_conversation" } }) });
    assert.ok(granted.asked && !granted.timedOut);
    assert.equal(await readFile(path.join(workspace, "parent-granted.txt"), "utf8"), "parent grant");
    // Controls: in the parent itself the open step reaches the model and the grant covers later edits.
    let parentBody;
    const parentControl = await toolTurn(group, parent.id, "UF_PARENT_CONTROL", [
      { name: "workspace_write_file", args: { path: "parent-control.txt", content: "parent grant reused" } },
    ], { script: (request, sequence) => {
      if (sequence > 0) return { chunks: ["done."] };
      parentBody = request.body;
      return { toolCalls: [{ id: "call_UF_PARENT_CONTROL_0", name: "workspace_write_file",
        arguments: JSON.stringify({ path: "parent-control.txt", content: "parent grant reused" }) }] };
    } });
    assert.ok(parentControl.started && !parentControl.timedOut);
    assert.ok(JSON.stringify(parentBody).includes("Parent-open-step-7c41"), "the parent's own request carries its open step");
    assert.ok((parentBody.tools ?? []).some((tool) => (tool.name ?? tool.function?.name) === "update_plan_step"));
    assert.equal(parentControl.approvals.length, 0, "the parent's conversation grant covers its later edit");
    assert.equal(await readFile(path.join(workspace, "parent-control.txt"), "utf8"), "parent grant reused");

    // ...and leaves a command approval unanswered while the side chat works.
    group.gateway.on("UF_PENDING", (_request, sequence) => sequence === 0
      ? { toolCalls: [{ id: "parent_pending_exec", name: "workspace_terminal_exec", arguments: JSON.stringify({ command: "touch parent-pending.txt" }) }] }
      : { chunks: ["Parent stopped."] });
    const parentPending = await group.client.send(parent.id, "[[UF_PENDING]] Create the pending file.");
    assert.ok(parentPending.started);
    const parentAsk = await group.client.waitFor((e) => e.event === "ask:required"
      && e.payload.conversationId === parent.id && e.t >= parentPending.tSend, 30_000);
    assert.ok(parentAsk, "the parent must be waiting on its own approval");

    const child = await group.client.command("fork_conversation", { conversationId: parent.id, fromMessageId: anchor.assistantMessageId });
    const childPlan = await group.client.command("get_workflow_state", { conversationId: child.id });
    assert.deepEqual(childPlan.steps, [], "the side chat starts without the parent's plan");

    let sideBody;
    const reference = await toolTurn(group, child.id, "UF_SIDE_ASK", [], {
      content: "[[UF_SIDE_ASK]] What does the parent's open step mean?",
      onApproval: APPROVE_ONCE,
      script(request) {
        sideBody = request.body;
        return { chunks: ["It is the parent's own step."] };
      },
    });
    assert.ok(reference.started && !reference.timedOut);
    assert.equal(reference.approvals.length, 0, "explaining the parent's step raises no approval");
    const sideWire = JSON.stringify(sideBody);
    assert.ok(sideWire.includes("Parent context before planning."), "the fork prefix is still sent as reference");
    assert.ok(!sideWire.includes("Parent-open-step-7c41"), "the parent's unfinished plan reached the side request");
    assert.ok(!sideWire.includes("parent-pending.txt"), "the parent's pending approval reached the side request");
    const toolNames = (sideBody.tools ?? []).map((tool) => tool.name ?? tool.function?.name);
    assert.ok(!toolNames.includes("update_plan_step"), "the side chat cannot advance the parent's plan");
    assert.deepEqual((await group.client.command("get_workflow_state", { conversationId: parent.id })).steps.map((s) => s.done), [false]);

    const sideWrite = await toolTurn(group, child.id, "UF_SIDE_WRITE", [
      { name: "workspace_write_file", args: { path: "side-own.txt", content: "side write" } },
    ], { content: "[[UF_SIDE_WRITE]] Write side-own.txt.", onApproval: APPROVE_ONCE });
    assert.ok(sideWrite.started && !sideWrite.timedOut);
    assert.equal(sideWrite.approvals.length, 1, "the parent's conversation grant must not approve the side write");
    assert.equal(await readFile(path.join(workspace, "side-own.txt"), "utf8"), "side write");

    await group.client.command("resolve_ask", { requestId: parentAsk.payload.requestId, approved: false, note: "denied", decision: { decision: "deny" } });
    assert.ok(await group.client.waitTerminal(parentPending.started.runId, 30_000));
    assert.deepEqual((await readdir(workspace)).sort(), ["parent-control.txt", "parent-granted.txt", "side-own.txt"]);
  } finally {
    await group.stop();
  }
});

test("[SIDE-01] memory recall in a side chat stops at the fork point", async (t) => {
  const tmpRoot = await mkdtemp(path.join(tmpdir(), "noexp-side-memory-"));
  const distDir = path.join(tmpRoot, "dist");
  t.after(() => rm(tmpRoot, { recursive: true, force: true }));
  await mkdir(distDir);
  await writeFile(path.join(distDir, "index.html"), "<!doctype html><title>Side chat acceptance</title>");
  const group = await startGroup({ binary: serverBinary().path, tmpRoot, distDir }, "side-memory");
  const ancestorFact = "zebra-ledger ancestor fact ANCESTOR-51";
  const lateFact = "zebra-ledger later fact LATE-93";
  const lateUnanchored = "zebra-ledger unanchored later fact UNANCHORED-17";
  const ownFact = "zebra-ledger side own fact SIDE-OWN-28";
  try {
    const palace = await group.client.command("save_palace", palaceConfig("side-memory-palace", "Side memory"));
    const parent = await newConversation(group, "Parent memory boundary");
    await group.client.command("mount_palaces", { conversationId: parent.id, palaceIds: [palace.id] });
    const remember = (content, conversationId, messageId) => group.client.command("remember_entry",
      { palaceId: palace.id, room: "general", content, conversationId, messageId, source: "explicit_model" });
    const turn = async (conversationId, tag, capture) => {
      let body;
      group.gateway.on(tag, (request) => {
        body = request.body;
        return { chunks: [`reply ${tag}`] };
      });
      const run = await runTracked(group, { conversationId, tag, content: `[[${tag}]] What do we know about zebra-ledger?`, settleMs: 0 });
      assert.equal(run.storedContent, `reply ${tag}`);
      return capture ? JSON.stringify(body) : run.assistantMessageId;
    };

    const anchor = await turn(parent.id, "MEM_EARLY");
    await remember(ancestorFact, parent.id, anchor);
    const late = await turn(parent.id, "MEM_LATE");
    const child = await group.client.command("fork_conversation", { conversationId: parent.id, fromMessageId: anchor });
    await remember(lateFact, parent.id, late);
    await remember(lateUnanchored, parent.id, null);
    await group.client.command("mount_palaces", { conversationId: child.id, palaceIds: [palace.id] });

    const parentWire = await turn(parent.id, "MEM_PARENT_CHECK", true);
    for (const fact of [ancestorFact, lateFact, lateUnanchored]) {
      assert.ok(parentWire.includes(fact), `control: the parent recalls "${fact}"`);
    }

    const sideWire = await turn(child.id, "MEM_SIDE_CHECK", true);
    assert.ok(sideWire.includes(ancestorFact), "a memory from the fork prefix is still recalled");
    assert.ok(!sideWire.includes("LATE-93"), "a memory from a parent message after the fork reached the side request");
    assert.ok(!sideWire.includes("UNANCHORED-17"), "a parent memory recorded after the fork reached the side request");

    const ownReply = (await group.client.command("get_conversation_tree", { conversationId: child.id })).activePath.at(-1).id;
    await remember(ownFact, child.id, ownReply);
    const ownWire = await turn(child.id, "MEM_SIDE_OWN", true);
    assert.ok(ownWire.includes(ownFact), "the side chat recalls what it recorded itself");
    assert.ok(!ownWire.includes("LATE-93"));
  } finally {
    await group.stop();
  }
});

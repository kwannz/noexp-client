import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { bundleAndImport } from "./helpers/ssr.mjs";
import { scratchDir } from "../scripts/lib/scratch-dir.mjs";

const OUT_DIR = scratchDir("card3-streaming-raf");

async function loadModules() {
  const [bufferMod, runStoreMod] = await Promise.all([
    bundleAndImport(OUT_DIR, "src/app/runStreamBuffer.ts", "runStreamBuffer.mjs"),
    bundleAndImport(OUT_DIR, "src/core/runStore.ts", "runStore.mjs"),
  ]);
  return { ...bufferMod, ...runStoreMod };
}

function makeBaseConversation(id = "conv-1") {
  return {
    id,
    title: "Test Chat",
    activeModel: "claude-sonnet-4-5",
    skillId: null,
    rootMessageId: null,
    createdAt: "2026-12-01T00:00:00Z",
    updatedAt: "2026-12-01T00:00:00Z",
    tags: [],
  };
}

function makeBaseTree(convId = "conv-1") {
  return {
    conversation: makeBaseConversation(convId),
    nodes: {},
    activePath: [],
    budget: {
      systemProtocolTokens: 0,
      globalRulesTokens: 0,
      skillTokens: 0,
      historyTokens: 0,
      mutedSavedTokens: 0,
      compactedSavedTokens: 0,
      activeCompactionsCount: 0,
      summaryTokens: 0,
      ragTokens: 0,
      storedOutputsCount: 0,
      totalContextTokens: 0,
      contextWindow: 128000,
      utilizationPct: 0,
      reportedContextTokens: null,
      trailingEstimateTokens: 0,
      windowIsEstimated: false,
    },
    interruptedRuns: [],
  };
}

test("[Card 3.6] instant placeholder insertion works for send_message and retry without getConversationTree", async () => {
  const { insertSendPlaceholderNodes, insertRetryPlaceholderNode } =
    await loadModules();

  const initial = makeBaseTree("conv-1");
  const afterSend = insertSendPlaceholderNodes(initial, {
    conversation: initial.conversation,
    conversationId: "conv-1",
    parentId: null,
    userMessageId: "user-1",
    assistantMessageId: "asst-1",
    userContent: "Hello world",
    attachments: [],
    model: "claude-sonnet-4-5",
  });

  assert.ok(afterSend, "tree should be updated synchronously");
  assert.equal(afterSend.activePath.length, 2);
  assert.equal(afterSend.activePath[0].id, "user-1");
  assert.equal(afterSend.activePath[0].role, "user");
  assert.equal(afterSend.activePath[0].content, "Hello world");
  assert.equal(afterSend.activePath[1].id, "asst-1");
  assert.equal(afterSend.activePath[1].role, "assistant");
  assert.equal(afterSend.activePath[1].content, "");
  assert.deepEqual(afterSend.nodes["user-1"].childrenIds, ["asst-1"]);
  assert.equal(afterSend.nodes["user-1"].activeChildId, "asst-1");

  // Retry inserts sibling assistant placeholder under user-1 immediately
  const afterRetry = insertRetryPlaceholderNode(afterSend, {
    conversationId: "conv-1",
    targetAssistantId: "asst-1",
    assistantMessageId: "asst-2",
    model: "gpt-4.1",
  });

  assert.ok(afterRetry);
  assert.deepEqual(afterRetry.nodes["user-1"].childrenIds, ["asst-1", "asst-2"]);
  assert.equal(afterRetry.nodes["user-1"].activeChildId, "asst-2");
  assert.equal(afterRetry.activePath.length, 2);
  assert.equal(afterRetry.activePath[1].id, "asst-2");
  assert.equal(afterRetry.activePath[1].model, "gpt-4.1");
});

test("[Card 3.6] 100 rapid deltas in one frame coalesce into <= 1 state update and preserve byte-identical text", async () => {
  const {
    createRunStreamCoordinator,
    insertSendPlaceholderNodes,
    useRunStore,
  } = await loadModules();

  useRunStore.getState().resetAll();

  let tree = insertSendPlaceholderNodes(makeBaseTree("conv-raf"), {
    conversation: makeBaseConversation("conv-raf"),
    conversationId: "conv-raf",
    parentId: null,
    userMessageId: "u-1",
    assistantMessageId: "a-1",
    userContent: "Stream 100 chunks",
    attachments: [],
    model: "claude-sonnet-4-5",
  });

  let setTreeViewCalls = 0;
  const setTreeView = (updater) => {
    setTreeViewCalls += 1;
    tree = typeof updater === "function" ? updater(tree) : updater;
  };

  let nextFrameId = 1;
  const frameQueue = new Map();
  const scheduleFrame = (cb) => {
    const id = nextFrameId++;
    frameQueue.set(id, cb);
    return id;
  };
  const cancelFrame = (id) => {
    frameQueue.delete(id);
  };
  const flushAnimationFrame = () => {
    const callbacks = Array.from(frameQueue.values());
    frameQueue.clear();
    for (const cb of callbacks) cb(16);
  };

  let runStoreNotifies = 0;
  const unsubStore = useRunStore.subscribe(() => {
    runStoreNotifies += 1;
  });

  const gapCalls = [];
  const coordinator = createRunStreamCoordinator({
    setTreeView,
    onSequenceGap: (gap, conversationId) => {
      gapCalls.push({ gap, conversationId });
    },
    scheduleFrame,
    cancelFrame,
  });

  useRunStore.getState().onSendResponse({
    runId: "run-100",
    conversationId: "conv-raf",
    assistantMessageId: "a-1",
  });
  coordinator.handlePhase({
    runId: "run-100",
    conversationId: "conv-raf",
    messageId: "a-1",
    phase: "streaming",
    detail: null,
    seq: 1,
    terminal: false,
  });

  const storeNotifiesAfterStart = runStoreNotifies;
  const setCallsAfterStart = setTreeViewCalls;

  const expectedParts = [];
  for (let i = 0; i < 100; i += 1) {
    const chunk = `chunk-${String(i).padStart(3, "0")}|`;
    expectedParts.push(chunk);
    coordinator.handleDelta({
      runId: "run-100",
      conversationId: "conv-raf",
      messageId: "a-1",
      delta: chunk,
      seq: i + 2,
    });
  }

  // Before the animation frame runs, 0 React tree state updates should have fired
  assert.equal(
    setTreeViewCalls - setCallsAfterStart,
    0,
    "deltas must buffer until animation frame",
  );
  // runStore must not spam 100 Zustand subscriber notifications while streaming unchanged phase
  assert.equal(
    runStoreNotifies - storeNotifiesAfterStart,
    0,
    "runStore should not notify subscribers on every steady-state delta",
  );
  assert.equal(frameQueue.size, 1, "exactly one rAF callback should be queued");

  flushAnimationFrame();

  assert.equal(
    setTreeViewCalls - setCallsAfterStart,
    1,
    "100 deltas in one frame must coalesce into <= 1 React state update",
  );
  assert.equal(
    tree.nodes["a-1"].content,
    expectedParts.join(""),
    "all 100 chunks must be preserved byte-identical",
  );
  assert.equal(gapCalls.length, 0);

  unsubStore();
  coordinator.dispose();
});

test("[Card 3.6] sequence gap triggers replay and run:done flushes pending deltas & merges incrementally", async () => {
  const {
    createRunStreamCoordinator,
    insertSendPlaceholderNodes,
    useRunStore,
  } = await loadModules();

  useRunStore.getState().resetAll();

  let tree = insertSendPlaceholderNodes(makeBaseTree("conv-gap"), {
    conversation: makeBaseConversation("conv-gap"),
    conversationId: "conv-gap",
    parentId: null,
    userMessageId: "u-g1",
    assistantMessageId: "a-g1",
    userContent: "Gap test",
    attachments: [],
    model: "claude-sonnet-4-5",
  });

  let setTreeViewCalls = 0;
  const setTreeView = (updater) => {
    setTreeViewCalls += 1;
    tree = typeof updater === "function" ? updater(tree) : updater;
  };

  let nextFrameId = 1;
  const frameQueue = new Map();
  const coordinator = createRunStreamCoordinator({
    setTreeView,
    onSequenceGap: (gap, conversationId) => {
      gaps.push({ gap, conversationId });
    },
    scheduleFrame: (cb) => {
      const id = nextFrameId++;
      frameQueue.set(id, cb);
      return id;
    },
    cancelFrame: (id) => {
      frameQueue.delete(id);
    },
  });

  const gaps = [];
  useRunStore.getState().onSendResponse({
    runId: "run-gap-1",
    conversationId: "conv-gap",
    assistantMessageId: "a-g1",
  });

  coordinator.handlePhase({
    runId: "run-gap-1",
    conversationId: "conv-gap",
    messageId: "a-g1",
    phase: "streaming",
    detail: null,
    seq: 1,
    terminal: false,
  });

  coordinator.handleDelta({
    runId: "run-gap-1",
    conversationId: "conv-gap",
    messageId: "a-g1",
    delta: "Hello ",
    seq: 2,
  });

  // Skip seq 3 -> send seq 4: MUST flush pending seq 2 and trigger gap replay!
  coordinator.handleDelta({
    runId: "run-gap-1",
    conversationId: "conv-gap",
    messageId: "a-g1",
    delta: "world!",
    seq: 4,
  });

  assert.equal(gaps.length, 1, "sequence gap must trigger replay callback");
  assert.deepEqual(gaps[0], {
    gap: { runId: "run-gap-1", expectedSeq: 3, receivedSeq: 4 },
    conversationId: "conv-gap",
  });
  assert.equal(tree.nodes["a-g1"].content, "Hello ");

  // Replay delivers both missing text packets. The server then reports usage before finishing the run.
  coordinator.handleDelta({
    runId: "run-gap-1",
    conversationId: "conv-gap",
    messageId: "a-g1",
    delta: "wonderful ",
    seq: 3,
  });
  coordinator.handleDelta({
    runId: "run-gap-1",
    conversationId: "conv-gap",
    messageId: "a-g1",
    delta: "world!",
    seq: 4,
  });

  const usage = { runId: "run-gap-1", conversationId: "conv-gap", messageId: "a-g1",
    turn: 1, inputTokens: 42, outputTokens: 17, seq: 5 };
  assert.equal(coordinator.handleUsage(usage).applied, true);
  assert.equal(coordinator.handleUsage(usage).applied, false, "replayed usage must not advance the cursor twice");
  // Before rAF fires, run:done arrives -> must flush seq 3+4 and merge metadata incrementally in-place
  const doneResult = coordinator.handleDone({
    runId: "run-gap-1",
    conversationId: "conv-gap",
    messageId: "a-g1",
    usage: {
      promptTokens: 42,
      completionTokens: 17,
      totalTokens: 59,
      costUsd: null,
    },
    budget: {
      ...tree.budget,
      totalContextTokens: 59,
    },
    reasoningDurationMs: 320,
    groundingWarnings: [],
    seq: 6,
    terminal: true,
  });

  assert.equal(doneResult.applied, true);
  assert.equal(doneResult.mergedInPlace, true);
  assert.equal(tree.nodes["a-g1"].content, "Hello wonderful world!");
  assert.equal(tree.nodes["a-g1"].tokenUsage?.totalTokens, 59);
  assert.equal(tree.nodes["a-g1"].reasoningDurationMs, 320);
  assert.equal(tree.budget.totalContextTokens, 59);
  assert.equal(frameQueue.size, 0, "pending rAF must be cancelled after immediate flush");

  coordinator.dispose();
});

test("[SIDE-01] one frame applies interleaved parent and side deltas to both conversations", async () => {
  const { createRunStreamCoordinator, insertSendPlaceholderNodes } = await loadModules();
  const trees = new Map();
  for (const id of ["parent", "side"]) {
    const tree = makeBaseTree(id);
    trees.set(id, insertSendPlaceholderNodes(tree, {
      conversation: tree.conversation, conversationId: id, parentId: null,
      userMessageId: `user-${id}`, assistantMessageId: `reply-${id}`,
      userContent: id, attachments: [], model: "gpt-6.1-terra",
    }));
  }
  const stream = createRunStreamCoordinator({
    getCurrentTree: (id) => trees.get(id),
    setTreeView: (update, id = "parent") => trees.set(id, update(trees.get(id))),
    scheduleFrame: () => 1, cancelFrame: () => {}, onSequenceGap: assert.fail,
  });
  try {
    for (const id of trees.keys()) {
      const event = { conversationId: id, runId: `run-${id}`, messageId: `reply-${id}` };
      stream.handlePhase({ ...event, phase: "streaming", seq: 1, terminal: false });
      stream.handleDelta({ ...event, delta: id, seq: 2 });
    }
    stream.flushNow();
    assert.deepEqual([...trees.values()].map((tree) => tree.activePath.at(-1).content), ["parent", "side"]);
  } finally {
    stream.dispose();
  }
});

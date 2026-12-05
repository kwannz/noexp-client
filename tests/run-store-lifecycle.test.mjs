/**
 * 职责：`useRunStore` 生命周期单点回归测试，验证终态不可逆、头部与中部序号缺口检测及本地未确认停止。
 * 边界与依赖：仅通过 `bundleAndImport` 加载真实 `src/core/runStore.ts`，不依赖外部进程或 mock。
 * 核心不变量/约束：已进入终态的 `RunPhase` 绝不被迟到的 `done`/`error`/`phase` 覆写；`prevSeq === 0 && seq > 1` 必须上报 `expectedSeq: 1` 缺口。
 */
import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import { bundleAndImport } from "./helpers/ssr.mjs";

const REPO = path.resolve(".");
let cachedRunStoreModule = null;

async function loadRunStore() {
  if (cachedRunStoreModule) return cachedRunStoreModule;
  const outDir = path.join(REPO, ".test-cache", "run-store");
  cachedRunStoreModule = await bundleAndImport(outDir, "src/core/runStore.ts", "runStore.mjs");
  return cachedRunStoreModule;
}

test("[Card 1.2] runStore is driven solely by sequenced backend events and never reverts terminal runs", async () => {
  const { useRunStore } = await loadRunStore();
  useRunStore.getState().resetAll();

  // Fast-fail race: terminal failure event arrives BEFORE send_message HTTP response
  const res1 = useRunStore.getState().onPhaseEvent({
    runId: "run-race",
    conversationId: "conv-1",
    messageId: "msg-1",
    phase: "compiling_prompt",
    detail: null,
    seq: 1,
    terminal: false,
  });
  assert.equal(res1.applied, true);
  assert.equal(useRunStore.getState().isConversationStreaming("conv-1"), true);

  const res2 = useRunStore.getState().onPhaseEvent({
    runId: "run-race",
    conversationId: "conv-1",
    messageId: "msg-1",
    phase: "failed",
    detail: "401 unauthorized",
    seq: 2,
    terminal: true,
  });
  assert.equal(res2.applied, true);
  assert.equal(useRunStore.getState().isConversationStreaming("conv-1"), false);

  // Late send_message response MUST NOT revert terminal run back to streaming
  useRunStore.getState().onSendResponse({
    runId: "run-race",
    conversationId: "conv-1",
    assistantMessageId: "msg-1",
  });
  assert.equal(useRunStore.getState().isConversationStreaming("conv-1"), false);
  assert.equal(useRunStore.getState().runs["run-race"].terminal, true);
  assert.equal(useRunStore.getState().runs["run-race"].phase, "failed");

  // Duplicate or out-of-order seq <= lastSeq is discarded
  const dup = useRunStore.getState().onPhaseEvent({
    runId: "run-race",
    conversationId: "conv-1",
    messageId: "msg-1",
    phase: "streaming",
    detail: null,
    seq: 1,
    terminal: false,
  });
  assert.equal(dup.applied, false);
  assert.equal(useRunStore.getState().runs["run-race"].phase, "failed");
});

test("[Card 1.2] runStore detects sequence gaps instead of ignoring them and supports unconfirmed stop", async () => {
  const { useRunStore } = await loadRunStore();
  useRunStore.getState().resetAll();

  useRunStore.getState().onSendResponse({
    runId: "run-gap",
    conversationId: "conv-2",
    assistantMessageId: "msg-2",
  });
  assert.equal(useRunStore.getState().isConversationStreaming("conv-2"), true);

  const first = useRunStore.getState().onPhaseEvent({
    runId: "run-gap",
    conversationId: "conv-2",
    messageId: "msg-2",
    phase: "streaming",
    detail: null,
    seq: 1,
    terminal: false,
  });
  assert.equal(first.applied, true);
  assert.equal(first.gap, null);

  // seq=4 arrives when lastSeq=1 -> MUST report gap instead of silently applying
  const gapped = useRunStore.getState().onStreamEvent({
    runId: "run-gap",
    conversationId: "conv-2",
    messageId: "msg-2",
    delta: "skipped chunks",
    seq: 4,
  });
  assert.equal(gapped.applied, false);
  assert.deepEqual(gapped.gap, {
    runId: "run-gap",
    expectedSeq: 2,
    receivedSeq: 4,
  });

  // CODE-AUDIT-01-CANCEL: a failed request cannot confirm that the backend stopped.
  useRunStore.getState().markUnconfirmedStop("run-gap");
  assert.equal(useRunStore.getState().isConversationStreaming("conv-2"), true);
  assert.equal(useRunStore.getState().runs["run-gap"].unconfirmedStop, true);
  assert.equal(useRunStore.getState().runs["run-gap"].phase, "streaming");
  const ids = { runId: "run-gap", conversationId: "conv-2", messageId: "msg-2" };
  assert.deepEqual(useRunStore.getState().onStreamEvent({ ...ids, seq: 2, delta: "still running" }), { applied: true, gap: null });
  assert.equal(useRunStore.getState().runs["run-gap"].unconfirmedStop, false);
  assert.deepEqual(useRunStore.getState().onDoneEvent({ ...ids, seq: 3, terminal: true, usage: null, budget: null, groundingWarnings: [] }), { applied: true, gap: null });
  assert.equal(useRunStore.getState().runs["run-gap"].phase, "completed");
});

test("[CE-07] runStore preserves terminal phase against conflicting done/error events and detects head sequence gaps", async () => {
  const { useRunStore } = await loadRunStore();
  useRunStore.getState().resetAll();

  // 1. Head gap when no event has been applied yet (prevSeq === 0 && seq > 1)
  useRunStore.getState().onSendResponse({
    runId: "run-head-gap",
    conversationId: "conv-head",
    assistantMessageId: "msg-head",
  });
  const headGap = useRunStore.getState().onStreamEvent({
    runId: "run-head-gap",
    conversationId: "conv-head",
    messageId: "msg-head",
    delta: "missed seq 1",
    seq: 2,
  });
  assert.equal(headGap.applied, false);
  assert.deepEqual(headGap.gap, {
    runId: "run-head-gap",
    expectedSeq: 1,
    receivedSeq: 2,
  });
  assert.equal(useRunStore.getState().runs["run-head-gap"].lastSeq, 0);

  // Cold run (before onSendResponse) also detects head gap at seq > 1
  const coldGap = useRunStore.getState().onPhaseEvent({
    runId: "run-cold-gap",
    conversationId: "conv-cold",
    messageId: "msg-cold",
    phase: "streaming",
    detail: null,
    seq: 3,
    terminal: false,
  });
  assert.equal(coldGap.applied, false);
  assert.deepEqual(coldGap.gap, {
    runId: "run-cold-gap",
    expectedSeq: 1,
    receivedSeq: 3,
  });

  // 2. Terminal phase is never overwritten by a conflicting onDoneEvent or onErrorEvent
  useRunStore.getState().onPhaseEvent({
    runId: "run-cancelled",
    conversationId: "conv-term",
    messageId: "msg-term",
    phase: "cancelled",
    detail: "Cancelled by user",
    seq: 1,
    terminal: true,
  });
  const lateDone = useRunStore.getState().onDoneEvent({
    runId: "run-cancelled",
    conversationId: "conv-term",
    messageId: "msg-term",
    usage: null,
    budget: null,
    reasoningDurationMs: null,
    groundingWarnings: [],
    seq: 2,
    terminal: true,
  });
  assert.equal(lateDone.applied, false);
  assert.equal(useRunStore.getState().runs["run-cancelled"].phase, "cancelled");
  assert.equal(useRunStore.getState().runs["run-cancelled"].detail, "Cancelled by user");

  useRunStore.getState().onDoneEvent({
    runId: "run-completed",
    conversationId: "conv-done",
    messageId: "msg-done",
    usage: null,
    budget: null,
    reasoningDurationMs: null,
    groundingWarnings: [],
    seq: 1,
    terminal: true,
  });
  const lateErr = useRunStore.getState().onErrorEvent({
    runId: "run-completed",
    conversationId: "conv-done",
    messageId: "msg-done",
    message: "late transport close",
    errorCode: "NET-001",
    seq: 2,
    terminal: true,
  });
  assert.equal(lateErr.applied, false);
  assert.equal(useRunStore.getState().runs["run-completed"].phase, "completed");
});

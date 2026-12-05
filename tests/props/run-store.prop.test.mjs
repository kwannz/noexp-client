/**
 * 职责：`src/core/runStore.ts` 的 `fast-check` 全称属性测试，覆盖任意事件序列终态幂等性与首帧/中段序号缺口重放。
 * 边界与依赖：位于 `tests/props/`，通过 `bundleAndImport` 加载真实 `src/core/runStore.ts`，零外部网络与零 mock。
 * 核心不变量/约束：`∀` 事件流，终态 `RunPhase` 一旦确立永不被后续事件覆写；`∀ prevSeq >= 0, seq > prevSeq + 1` 必返回精确缺口并支持无损重放。
 */
import test from "node:test";
import assert from "node:assert/strict";
import path from "node:path";
import fc from "fast-check";
import { bundleAndImport } from "../helpers/ssr.mjs";

const REPO = path.resolve(".");
let cachedModule = null;

async function loadRunStore() {
  if (cachedModule) return cachedModule;
  const outDir = path.join(REPO, ".test-cache", "run-store-prop");
  cachedModule = await bundleAndImport(outDir, "src/core/runStore.ts", "runStore.mjs");
  return cachedModule;
}

const NON_TERMINAL_PHASES = [
  "idle",
  "compiling_prompt",
  "streaming",
  "executing_tool",
  "awaiting_approval",
  "self_healing",
];

const TERMINAL_PHASES = ["completed", "cancelled", "failed", "interrupted"];
const ALL_PHASES = [...NON_TERMINAL_PHASES, ...TERMINAL_PHASES];

function isTerminalPhase(phase) {
  return TERMINAL_PHASES.includes(phase);
}

const seqArb = fc.oneof(
  fc.constant(null),
  fc.constant(0),
  fc.integer({ min: 1, max: 16 }),
);

const runIdArb = fc.constantFrom("run-a", "run-b", "run-c");
const convIdForRun = (runId) => (runId === "run-c" ? "conv-2" : "conv-1");
const msgIdForRun = (runId) => `msg-${runId}`;

const actionArb = fc.oneof(
  fc.record({ kind: fc.constant("send"), runId: runIdArb }),
  fc.record({
    kind: fc.constant("phase"),
    runId: runIdArb,
    phase: fc.constantFrom(...ALL_PHASES),
    detail: fc.option(fc.string({ maxLength: 24 }), { nil: null }),
    seq: seqArb,
  }),
  fc.record({
    kind: fc.constant("stream"),
    runId: runIdArb,
    delta: fc.string({ minLength: 1, maxLength: 16 }),
    seq: seqArb,
  }),
  fc.record({
    kind: fc.constant("attemptReset"),
    runId: runIdArb,
    seq: seqArb,
  }),
  fc.record({
    kind: fc.constant("done"),
    runId: runIdArb,
    seq: seqArb,
  }),
  fc.record({
    kind: fc.constant("error"),
    runId: runIdArb,
    terminal: fc.boolean(),
    message: fc.string({ minLength: 1, maxLength: 24 }),
    seq: seqArb,
  }),
  fc.record({ kind: fc.constant("unconfirmedStop"), runId: runIdArb }),
);

test("[CE-07][prop] terminal RunPhase is strictly monotonic and idempotent across arbitrary event streams", async () => {
  const { useRunStore, selectConversationRunView } = await loadRunStore();

  fc.assert(
    fc.property(fc.array(actionArb, { minLength: 1, maxLength: 40 }), (actions) => {
      useRunStore.getState().resetAll();
      const lockedTerminalByRun = new Map();

      for (const act of actions) {
        const store = useRunStore.getState();
        const before = store.runs[act.runId];
        const prevSeq = before ? before.lastSeq : 0;
        const conversationId = convIdForRun(act.runId);
        const messageId = msgIdForRun(act.runId);

        let res = null;
        if (act.kind === "send") {
          store.onSendResponse({ runId: act.runId, conversationId, assistantMessageId: messageId });
        } else if (act.kind === "unconfirmedStop") {
          store.markUnconfirmedStop(act.runId);
        } else if (act.kind === "phase") {
          res = store.onPhaseEvent({
            runId: act.runId,
            conversationId,
            messageId,
            phase: act.phase,
            detail: act.detail,
            seq: act.seq,
            terminal: isTerminalPhase(act.phase),
          });
        } else if (act.kind === "stream") {
          res = store.onStreamEvent({
            runId: act.runId,
            conversationId,
            messageId,
            delta: act.delta,
            seq: act.seq,
          });
        } else if (act.kind === "attemptReset") {
          res = store.onAttemptResetEvent({
            runId: act.runId,
            conversationId,
            messageId,
            turn: 1,
            attempt: 2,
            reason: "retry",
            seq: act.seq,
          });
        } else if (act.kind === "done") {
          res = store.onDoneEvent({
            runId: act.runId,
            conversationId,
            messageId,
            usage: null,
            budget: null,
            reasoningDurationMs: null,
            groundingWarnings: [],
            seq: act.seq,
            terminal: true,
          });
        } else if (act.kind === "error") {
          res = store.onErrorEvent({
            runId: act.runId,
            conversationId,
            messageId,
            message: act.message,
            errorCode: "NET-001",
            seq: act.seq,
            terminal: act.terminal,
          });
        }

        const after = useRunStore.getState().runs[act.runId];

        // Sequence invariant on sequenced actions
        if (res !== null && typeof act.seq === "number" && act.seq > 0) {
          if (act.seq <= prevSeq) {
            assert.equal(res.applied, false);
            assert.equal(res.gap, null);
          } else if (act.seq > prevSeq + 1) {
            assert.equal(res.applied, false);
            assert.deepEqual(res.gap, {
              runId: act.runId,
              expectedSeq: prevSeq + 1,
              receivedSeq: act.seq,
            });
          }
        }

        if (after) {
          assert.ok(after.lastSeq >= prevSeq, "lastSeq must never regress");
          assert.equal(after.terminal, isTerminalPhase(after.phase));
        }

        // Terminal lock invariant: once a run enters a terminal phase P, it NEVER changes phase or reverts terminal
        const lockedPhase = lockedTerminalByRun.get(act.runId);
        if (lockedPhase !== undefined) {
          assert.ok(after, "terminal run entry must never disappear");
          assert.equal(after.terminal, true, "terminal flag must never revert to false");
          assert.equal(
            after.phase,
            lockedPhase,
            `terminal phase '${lockedPhase}' must never be overwritten by '${act.kind}'`,
          );
          // Non-terminal events or conflicting terminal events must not report applied: true
          if (res !== null) {
            const isCompanion =
              (act.kind === "done" && lockedPhase === "completed") ||
              (act.kind === "error" && act.terminal && lockedPhase === "failed") ||
              (act.kind === "phase" && act.phase === lockedPhase);
            if (!isCompanion) {
              assert.equal(res.applied, false);
            }
          }
        } else if (after?.terminal) {
          lockedTerminalByRun.set(act.runId, after.phase);
        }

        // Conversation view consistency invariant
        for (const cid of ["conv-1", "conv-2"]) {
          const state = useRunStore.getState();
          const view = selectConversationRunView(
            state.runs,
            state.latestRunIdByConversation,
            cid,
          );
          assert.equal(view.isStreaming, state.isConversationStreaming(cid));
        }
      }
    }),
    { numRuns: 300 },
  );
});

test("[CE-07][prop] head and mid sequence gaps always report exact expectedSeq and recover cleanly on replay", async () => {
  const { useRunStore } = await loadRunStore();

  fc.assert(
    fc.property(
      fc.boolean(),
      fc.integer({ min: 0, max: 8 }),
      fc.integer({ min: 2, max: 10 }),
      fc.constantFrom("phase", "stream", "attemptReset", "done", "error"),
      (seedSendResponse, prefixLen, jump, gappedKind) => {
        useRunStore.getState().resetAll();
        const runId = "run-seq-prop";
        const conversationId = "conv-seq";
        const messageId = "msg-seq";

        if (seedSendResponse) {
          useRunStore.getState().onSendResponse({
            runId,
            conversationId,
            assistantMessageId: messageId,
          });
        }

        for (let s = 1; s <= prefixLen; s += 1) {
          const applied = useRunStore.getState().onStreamEvent({
            runId,
            conversationId,
            messageId,
            delta: `chunk-${s}`,
            seq: s,
          });
          assert.equal(applied.applied, true);
          assert.equal(applied.gap, null);
        }

        const gappedSeq = prefixLen + jump;
        const dispatchAt = (seq, kind) => {
          const st = useRunStore.getState();
          if (kind === "phase") {
            return st.onPhaseEvent({
              runId,
              conversationId,
              messageId,
              phase: "streaming",
              detail: null,
              seq,
              terminal: false,
            });
          }
          if (kind === "stream") {
            return st.onStreamEvent({
              runId,
              conversationId,
              messageId,
              delta: `d-${seq}`,
              seq,
            });
          }
          if (kind === "attemptReset") {
            return st.onAttemptResetEvent({
              runId,
              conversationId,
              messageId,
              turn: 1,
              attempt: 2,
              reason: "retry",
              seq,
            });
          }
          if (kind === "done") {
            return st.onDoneEvent({
              runId,
              conversationId,
              messageId,
              usage: null,
              budget: null,
              reasoningDurationMs: null,
              groundingWarnings: [],
              seq,
              terminal: true,
            });
          }
          return st.onErrorEvent({
            runId,
            conversationId,
            messageId,
            message: "failed",
            errorCode: "NET-001",
            seq,
            terminal: true,
          });
        };

        const gappedResult = dispatchAt(gappedSeq, gappedKind);
        assert.equal(gappedResult.applied, false);
        assert.deepEqual(gappedResult.gap, {
          runId,
          expectedSeq: prefixLen + 1,
          receivedSeq: gappedSeq,
        });
        assert.equal(useRunStore.getState().runs[runId]?.lastSeq ?? 0, prefixLen);

        // Replay missing frames (prefixLen + 1 .. gappedSeq - 1) as stream events, then gappedSeq
        for (let s = prefixLen + 1; s < gappedSeq; s += 1) {
          const fill = dispatchAt(s, "stream");
          assert.equal(fill.applied, true);
          assert.equal(fill.gap, null);
        }
        const finalRes = dispatchAt(gappedSeq, gappedKind);
        assert.equal(finalRes.applied, true);
        assert.equal(finalRes.gap, null);
        assert.equal(useRunStore.getState().runs[runId].lastSeq, gappedSeq);
      },
    ),
    { numRuns: 200 },
  );
});


test("[CODE-AUDIT-01-CANCEL][prop] an unconfirmed stop preserves every subsequent backend event and terminal outcome", async () => {
  const { useRunStore } = await loadRunStore();
  fc.assert(fc.property(
    fc.array(fc.string({ minLength: 1, maxLength: 30 }), { minLength: 1, maxLength: 24 }),
    fc.nat(),
    fc.constantFrom("completed", "cancelled", "failed", "interrupted"),
    (chunks, stopAt, terminalPhase) => {
      useRunStore.getState().resetAll();
      const ids = { runId: "unconfirmed", conversationId: "conv-unconfirmed", messageId: "reply" };
      useRunStore.getState().onPhaseEvent({ ...ids, seq: 1, phase: "streaming", detail: null, terminal: false });
      for (let index = 0; index < chunks.length; index++) {
        if (index === stopAt % chunks.length) {
          useRunStore.getState().markUnconfirmedStop(ids.runId);
          assert.equal(useRunStore.getState().activeRunForConversation(ids.conversationId)?.runId, ids.runId,
            "a failed cancellation must leave Stop available");
          assert.equal(useRunStore.getState().runs[ids.runId].terminal, false);
        }
        assert.deepEqual(useRunStore.getState().onStreamEvent({ ...ids, seq: index + 2, delta: chunks[index] }),
          { applied: true, gap: null });
      }
      assert.deepEqual(useRunStore.getState().onPhaseEvent({ ...ids, seq: chunks.length + 2,
        phase: terminalPhase, detail: null, terminal: true }), { applied: true, gap: null });
      useRunStore.getState().markUnconfirmedStop(ids.runId);
      const final = useRunStore.getState().runs[ids.runId];
      assert.equal(final.phase, terminalPhase);
      assert.equal(final.terminal, true);
      assert.equal(final.unconfirmedStop, false);
      assert.equal(final.lastSeq, chunks.length + 2);
    },
  ), { numRuns: 512 });
});

test("[PE10-ORDER-01][prop] duplicate and delayed deltas never rewind accepted sequence", async () => {
  const { useRunStore } = await loadRunStore();
  fc.assert(fc.property(fc.array(fc.nat({ max: 32 }), { minLength: 1, maxLength: 80 }), (delayed) => {
    useRunStore.getState().resetAll();
    const payload = { runId: "pe10-run", conversationId: "pe10-conv", messageId: "pe10-msg" };
    for (let seq = 1; seq <= 33; seq++) {
      assert.equal(useRunStore.getState().onStreamEvent({ ...payload, seq, delta: `中文${seq}` }).applied, true);
    }
    const before = JSON.stringify(useRunStore.getState().runs);
    for (const seq of delayed) {
      assert.equal(useRunStore.getState().onStreamEvent({ ...payload, seq: seq + 1, delta: "stale" }).applied, false);
    }
    assert.equal(JSON.stringify(useRunStore.getState().runs), before);
    assert.equal(useRunStore.getState().onStreamEvent({ ...payload, seq: 34, delta: "fresh" }).applied, true);
  }), { numRuns: 512 });
});

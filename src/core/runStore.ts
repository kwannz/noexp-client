/**
 * 职责：前端运行生命周期唯一事实源（`runs`、`latestRunIdByConversation`、阶段与终态标记），严格由后端定序事件驱动。
 * 边界与依赖：属于 `src/core/` 公共核心层，仅依赖 `zustand`、`@/core/bindings` 与 `@/core/log`，不引用任何 `features/` 模块。
 * 核心不变量/约束：终态 `RunPhase` 一旦确立永不回退或被异构终态覆写；`prevSeq >= 0` 下任意 `seq > prevSeq + 1` 均上报缺口触发重放。
 */
import { create } from "zustand";
import type {
  RunAttemptResetPayload,
  RunDeltaPayload,
  RunUsagePayload,
  RunDonePayload,
  RunErrorPayload,
  RunPhase,
  RunPhasePayload,
} from "@/core/bindings";
import { logError } from "@/core/log";

export interface RunSequenceGap {
  runId: string;
  expectedSeq: number;
  receivedSeq: number;
}

export interface RunEventApplyResult {
  applied: boolean;
  gap: RunSequenceGap | null;
}

export interface RunRuntimeState {
  runId: string;
  conversationId: string;
  messageId: string;
  lastSeq: number;
  phase: RunPhase;
  detail: string | null;
  terminal: boolean;
  unconfirmedStop: boolean;
  updatedAt: number;
}

function isTerminalRunPhase(phase: RunPhase): boolean {
  switch (phase) {
    case "completed":
    case "cancelled":
    case "failed":
    case "interrupted":
      return true;
    case "idle":
    case "compiling_prompt":
    case "streaming":
    case "executing_tool":
    case "awaiting_approval":
    case "self_healing":
      return false;
    default: {
      const _exhaustive: never = phase;
      return _exhaustive;
    }
  }
}

interface RunStoreState {
  runs: Record<string, RunRuntimeState>;
  latestRunIdByConversation: Record<string, string>;
  onSendResponse: (params: {
    runId: string;
    conversationId: string;
    assistantMessageId: string;
  }) => void;
  onPhaseEvent: (ev: RunPhasePayload) => RunEventApplyResult;
  onStreamEvent: (ev: RunDeltaPayload | RunUsagePayload) => RunEventApplyResult;
  onAttemptResetEvent: (ev: RunAttemptResetPayload) => RunEventApplyResult;
  onDoneEvent: (ev: RunDonePayload) => RunEventApplyResult;
  onErrorEvent: (ev: RunErrorPayload) => RunEventApplyResult;
  markUnconfirmedStop: (runId: string) => void;
  isConversationStreaming: (conversationId: string | null) => boolean;
  activeRunForConversation: (
    conversationId: string | null,
  ) => RunRuntimeState | null;
  latestRunForConversation: (
    conversationId: string | null,
  ) => RunRuntimeState | null;
  resetAll: () => void;
}

function checkSequence(
  existing: RunRuntimeState | undefined,
  runId: string,
  seq: number | null | undefined,
): { ok: boolean; gap: RunSequenceGap | null; nextSeq: number } {
  const prevSeq = existing ? existing.lastSeq : 0;
  if (typeof seq !== "number" || !Number.isFinite(seq) || seq <= 0) {
    return { ok: true, gap: null, nextSeq: prevSeq };
  }
  const normalized = Math.trunc(seq);
  if (normalized <= prevSeq) {
    return { ok: false, gap: null, nextSeq: prevSeq };
  }
  if (normalized > prevSeq + 1) {
    return {
      ok: false,
      gap: {
        runId,
        expectedSeq: prevSeq + 1,
        receivedSeq: normalized,
      },
      nextSeq: prevSeq,
    };
  }
  return { ok: true, gap: null, nextSeq: normalized };
}

export const useRunStore = create<RunStoreState>((set, get) => ({
  runs: {},
  latestRunIdByConversation: {},

  // M4 invariant: send_message response only creates an entry if no backend event has arrived yet.
  // It NEVER overwrites an existing entry or reverts a terminal run back to running.
  onSendResponse: ({ runId, conversationId, assistantMessageId }) => {
    set((state) => {
      if (state.runs[runId]) {
        return state;
      }
      const nextRun: RunRuntimeState = {
        runId,
        conversationId,
        messageId: assistantMessageId,
        lastSeq: 0,
        phase: "compiling_prompt",
        detail: null,
        terminal: false,
        unconfirmedStop: false,
        updatedAt: Date.now(),
      };
      return {
        runs: { ...state.runs, [runId]: nextRun },
        latestRunIdByConversation: {
          ...state.latestRunIdByConversation,
          [conversationId]: runId,
        },
      };
    });
  },

  onPhaseEvent: (ev) => {
    const existing = get().runs[ev.runId];
    const seqCheck = checkSequence(existing, ev.runId, ev.seq);
    if (!seqCheck.ok) {
      return { applied: false, gap: seqCheck.gap };
    }
    const incomingTerminal = Boolean(ev.terminal) || isTerminalRunPhase(ev.phase);
    if (existing?.terminal) {
      if (!incomingTerminal || existing.phase !== ev.phase) {
        logError(
          "run-store",
          "non_terminal_phase_after_terminal_rejected",
          `[RUN-050] Rejected phase '${ev.phase}' after terminal phase '${existing.phase}' for run ${ev.runId}`,
          ev.runId,
        );
        return { applied: false, gap: null };
      }
    }
    const nextRun: RunRuntimeState = {
      runId: ev.runId,
      conversationId: ev.conversationId,
      messageId: ev.messageId || (existing ? existing.messageId : ""),
      lastSeq: seqCheck.nextSeq,
      phase: existing?.terminal ? existing.phase : ev.phase,
      detail: existing?.terminal ? (ev.detail ?? existing.detail) : (ev.detail ?? null),
      terminal: Boolean(existing?.terminal || incomingTerminal),
      unconfirmedStop: false,
      updatedAt: Date.now(),
    };
    set((state) => ({
      runs: { ...state.runs, [ev.runId]: nextRun },
      latestRunIdByConversation: {
        ...state.latestRunIdByConversation,
        [ev.conversationId]: ev.runId,
      },
    }));
    return { applied: true, gap: null };
  },

  onStreamEvent: (ev) => {
    const state = get();
    const existing = state.runs[ev.runId];
    const seqCheck = checkSequence(existing, ev.runId, ev.seq);
    if (!seqCheck.ok) {
      return { applied: false, gap: seqCheck.gap };
    }
    if (existing?.terminal) {
      return { applied: false, gap: null };
    }
    const nextMessageId = ev.messageId || (existing ? existing.messageId : "");
    const nextPhase = existing ? existing.phase : "streaming";
    // Steady-state streaming fast path (M13 #9): when the run is already active with the same
    // phase/messageId/latest mapping, advance lastSeq in place so Zustand subscribers (App.tsx)
    // do not re-render on every raw delta packet before rAF coalescing flushes.
    if (
      existing &&
      !existing.unconfirmedStop &&
      existing.messageId === nextMessageId &&
      existing.phase === nextPhase &&
      state.latestRunIdByConversation[ev.conversationId] === ev.runId
    ) {
      existing.lastSeq = seqCheck.nextSeq;
      existing.updatedAt = Date.now();
      return { applied: true, gap: null };
    }
    const nextRun: RunRuntimeState = {
      runId: ev.runId,
      conversationId: ev.conversationId,
      messageId: nextMessageId,
      lastSeq: seqCheck.nextSeq,
      phase: nextPhase,
      detail: existing ? existing.detail : null,
      terminal: false,
      unconfirmedStop: false,
      updatedAt: Date.now(),
    };
    set((prev) => ({
      runs: { ...prev.runs, [ev.runId]: nextRun },
      latestRunIdByConversation: {
        ...prev.latestRunIdByConversation,
        [ev.conversationId]: ev.runId,
      },
    }));
    return { applied: true, gap: null };
  },

  onAttemptResetEvent: (ev) => {
    const state = get();
    const existing = state.runs[ev.runId];
    const seqCheck = checkSequence(existing, ev.runId, ev.seq);
    if (!seqCheck.ok) {
      return { applied: false, gap: seqCheck.gap };
    }
    if (existing?.terminal) {
      return { applied: false, gap: null };
    }
    if (existing) {
      existing.lastSeq = seqCheck.nextSeq;
      existing.updatedAt = Date.now();
      return { applied: true, gap: null };
    }
    const nextRun: RunRuntimeState = {
      runId: ev.runId,
      conversationId: ev.conversationId,
      messageId: ev.messageId,
      lastSeq: seqCheck.nextSeq,
      phase: "self_healing",
      detail: null,
      terminal: false,
      unconfirmedStop: false,
      updatedAt: Date.now(),
    };
    set((prev) => ({
      runs: { ...prev.runs, [ev.runId]: nextRun },
      latestRunIdByConversation: {
        ...prev.latestRunIdByConversation,
        [ev.conversationId]: ev.runId,
      },
    }));
    return { applied: true, gap: null };
  },

  onDoneEvent: (ev) => {
    const existing = get().runs[ev.runId];
    const seqCheck = checkSequence(existing, ev.runId, ev.seq);
    if (!seqCheck.ok) {
      return { applied: false, gap: seqCheck.gap };
    }
    if (existing?.terminal && existing.phase !== "completed") {
      return { applied: false, gap: null };
    }
    const nextRun: RunRuntimeState = {
      runId: ev.runId,
      conversationId: ev.conversationId,
      messageId: ev.messageId || (existing ? existing.messageId : ""),
      lastSeq: seqCheck.nextSeq,
      phase: "completed",
      detail: existing?.terminal ? existing.detail : null,
      terminal: true,
      unconfirmedStop: false,
      updatedAt: Date.now(),
    };
    set((state) => ({
      runs: { ...state.runs, [ev.runId]: nextRun },
      latestRunIdByConversation: {
        ...state.latestRunIdByConversation,
        [ev.conversationId]: ev.runId,
      },
    }));
    return { applied: true, gap: null };
  },

  onErrorEvent: (ev) => {
    const existing = get().runs[ev.runId];
    const seqCheck = checkSequence(existing, ev.runId, ev.seq);
    if (!seqCheck.ok) {
      return { applied: false, gap: seqCheck.gap };
    }
    const isTerminal = Boolean(ev.terminal);
    if (existing?.terminal) {
      if (!isTerminal || existing.phase !== "failed") {
        return { applied: false, gap: null };
      }
    }
    const nextRun: RunRuntimeState = {
      runId: ev.runId,
      conversationId: ev.conversationId,
      messageId: ev.messageId || (existing ? existing.messageId : ""),
      lastSeq: seqCheck.nextSeq,
      phase: existing?.terminal
        ? existing.phase
        : isTerminal
          ? "failed"
          : existing
            ? existing.phase
            : "self_healing",
      detail: ev.message || (existing ? existing.detail : null),
      terminal: Boolean(existing?.terminal || isTerminal),
      unconfirmedStop: existing && !isTerminal ? existing.unconfirmedStop : false,
      updatedAt: Date.now(),
    };
    set((state) => ({
      runs: { ...state.runs, [ev.runId]: nextRun },
      latestRunIdByConversation: {
        ...state.latestRunIdByConversation,
        [ev.conversationId]: ev.runId,
      },
    }));
    return { applied: true, gap: null };
  },

  markUnconfirmedStop: (runId) => {
    set((state) => {
      const existing = state.runs[runId];
      if (!existing || existing.terminal) return state;
      return {
        runs: {
          ...state.runs,
          [runId]: {
            ...existing,
            phase: "cancelled",
            terminal: true,
            unconfirmedStop: true,
            updatedAt: Date.now(),
          },
        },
      };
    });
  },

  isConversationStreaming: (conversationId) => {
    if (!conversationId) return false;
    const runs = get().runs;
    for (const run of Object.values(runs)) {
      if (run.conversationId === conversationId && !run.terminal) {
        return true;
      }
    }
    return false;
  },

  activeRunForConversation: (conversationId) => {
    if (!conversationId) return null;
    const runs = get().runs;
    let latestActive: RunRuntimeState | null = null;
    for (const run of Object.values(runs)) {
      if (run.conversationId === conversationId && !run.terminal) {
        if (!latestActive || run.updatedAt >= latestActive.updatedAt) {
          latestActive = run;
        }
      }
    }
    return latestActive;
  },

  latestRunForConversation: (conversationId) => {
    if (!conversationId) return null;
    const state = get();
    const runId = state.latestRunIdByConversation[conversationId];
    if (!runId) return null;
    return state.runs[runId] ?? null;
  },

  resetAll: () => set({ runs: {}, latestRunIdByConversation: {} }),
}));

export function selectConversationRunView(
  runs: Record<string, RunRuntimeState>,
  latestRunIdByConversation: Record<string, string>,
  conversationId: string | null,
): {
  activeRunId: string | null;
  streamingMessageId: string | null;
  harnessPhase: RunPhase;
  phaseDetail: string | null;
  isStreaming: boolean;
} {
  if (!conversationId) {
    return {
      activeRunId: null,
      streamingMessageId: null,
      harnessPhase: "idle",
      phaseDetail: null,
      isStreaming: false,
    };
  }
  let activeRun: RunRuntimeState | null = null;
  for (const run of Object.values(runs)) {
    if (run.conversationId === conversationId && !run.terminal) {
      if (!activeRun || run.updatedAt >= activeRun.updatedAt) {
        activeRun = run;
      }
    }
  }
  if (activeRun) {
    return {
      activeRunId: activeRun.runId,
      streamingMessageId: activeRun.messageId,
      harnessPhase: activeRun.phase,
      phaseDetail: activeRun.detail,
      isStreaming: true,
    };
  }
  const latestId = latestRunIdByConversation[conversationId];
  const latestRun = latestId ? (runs[latestId] ?? null) : null;
  return {
    activeRunId: null,
    streamingMessageId: null,
    harnessPhase: latestRun ? latestRun.phase : "idle",
    phaseDetail: latestRun ? latestRun.detail : null,
    isStreaming: false,
  };
}

/**
 * Reads the current non-terminal runId for a conversation directly from `useRunStore`,
 * avoiding duplicate React `activeRunIdRef` copies across hooks (M12 #6).
 */
export function getActiveRunIdForConversation(
  conversationId: string | null,
): string | null {
  return useRunStore.getState().activeRunForConversation(conversationId)?.runId ?? null;
}

export function selectRunningConversationIds(
  runs: Record<string, RunRuntimeState>,
): Set<string> {
  const active = new Set<string>();
  for (const run of Object.values(runs)) {
    if (!run.terminal) {
      active.add(run.conversationId);
    }
  }
  return active;
}

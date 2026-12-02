import { create } from "zustand";
import type { FanoutSessionView } from "@/core/bindings";
import { ipc } from "@/core/transport";
import { logWarn } from "@/core/log";
import { extractErrorMessage } from "@/ui/utils";

/** What the last finished action left behind when no comparison remains to show. */
export type FanoutOutcome = "discarded";

interface LateResult {
  error: string | null;
  outcome: FanoutOutcome | null;
}

interface FanoutStoreState {
  /** The task whose comparison, failure and outcome this state describes. */
  owner: string | null;
  session: FanoutSessionView | null;
  selectedBranchId: string | null;
  loading: boolean;
  /** A start request is in flight; the server answers it only after every agent has finished. */
  starting: boolean;
  mutating: boolean;
  error: string | null;
  outcome: FanoutOutcome | null;
  /** Why a merge or discard of this task failed after the task was left; reads never replace it. */
  lateError: string | null;
  /** Merge or discard results that finished after their task was left, per task, until it is shown again. */
  late: Record<string, LateResult>;
  loadForConversation: (conversationId: string | null) => Promise<void>;
  refreshSession: (sessionId: string) => Promise<void>;
  startFanout: (
    conversationId: string,
    prompt: string,
    targets: string[],
  ) => Promise<FanoutSessionView | null>;
  selectBranch: (branchId: string) => void;
  mergeSelected: (branchId: string) => Promise<FanoutSessionView | null>;
  discardSession: () => Promise<FanoutSessionView | null>;
  /** Clears the current failure; a late merge or discard failure stays until the user acts in its task. */
  clearError: () => void;
}

function pickSelectedBranchId(
  session: FanoutSessionView | null,
  current: string | null,
): string | null {
  if (!session || session.branches.length === 0) return null;
  if (current && session.branches.some((b) => b.branchId === current)) {
    return current;
  }
  const preferred =
    session.branches.find((b) => b.status === "completed") ??
    session.branches[0];
  return preferred ? preferred.branchId : null;
}

/** A discarded comparison is gone for the user; it is reported as an outcome, not shown as a session. */
function settle(next: FanoutSessionView | null, current: string | null) {
  if (next?.status === "discarded") return { session: null, selectedBranchId: null, outcome: "discarded" as const };
  return { session: next, selectedBranchId: pickSelectedBranchId(next, current) };
}

/** A merge or discard whose task is no longer shown keeps its result, under that task, for when it is shown again. */
function finishedElsewhere(owner: string | null, error: string | null, outcome: FanoutOutcome | null) {
  return (state: { late: Record<string, LateResult> }) =>
    owner ? { mutating: false, late: { ...state.late, [owner]: { error, outcome } } } : { mutating: false };
}

export const useFanoutStore = create<FanoutStoreState>((set, get) => {
  /**
   * One merge or discard runs at a time: a second one would act on a comparison the first is still
   * changing. The running one is already shown as in progress, so the refusal is only logged.
   */
  function refusedWhileMutating(action: "merge" | "discard"): boolean {
    if (!get().mutating) return false;
    logWarn("fanout", `${action}_refused_while_mutating`, "another merge or discard is still running");
    return true;
  }

  return {
    owner: null,
    session: null,
    selectedBranchId: null,
    loading: false,
    starting: false,
    mutating: false,
    error: null,
    outcome: null,
    lateError: null,
    late: {},

    async loadForConversation(conversationId) {
      if (get().owner !== conversationId) {
        set((state) => {
          const { [conversationId ?? ""]: back, ...rest } = state.late;
          return {
            owner: conversationId, session: null, selectedBranchId: null, starting: false,
            error: null, outcome: back?.outcome ?? null, lateError: back?.error ?? null, late: rest,
          };
        });
      }
      if (!conversationId) return;
      set({ loading: true, error: null });
      try {
        const next = await ipc.getFanoutSession({ conversationId });
        if (get().owner !== conversationId) return;
        const active = next && next.status !== "discarded" ? next : null;
        set((state) => ({
          session: active,
          selectedBranchId: pickSelectedBranchId(active, state.selectedBranchId),
          loading: false,
        }));
      } catch (err) {
        if (get().owner !== conversationId) return;
        set({ loading: false, error: extractErrorMessage(err) });
      }
    },

    async refreshSession(sessionId) {
      if (!sessionId) return;
      const owner = get().owner;
      try {
        const next = await ipc.getFanoutSession({ sessionId });
        if (get().owner !== owner || (next && next.conversationId !== owner)) return;
        set((state) => ({ ...settle(next, state.selectedBranchId), error: null }));
      } catch (err) {
        if (get().owner === owner) set({ error: extractErrorMessage(err) });
      }
    },

    async startFanout(conversationId, prompt, targets) {
      set({ owner: conversationId, starting: true, error: null, outcome: null, lateError: null });
      try {
        const created = await ipc.startPromptFanout(conversationId, prompt, targets);
        if (get().owner === conversationId) set({ ...settle(created, null), starting: false, error: null });
        return created;
      } catch (err) {
        if (get().owner === conversationId) set({ starting: false, error: extractErrorMessage(err) });
        return null;
      }
    },

    selectBranch(branchId) {
      set({ selectedBranchId: branchId });
    },

    async mergeSelected(branchId) {
      const { owner, session: current } = get();
      if (!current) return null;
      if (refusedWhileMutating("merge")) return null;
      set({ mutating: true, error: null, lateError: null });
      try {
        const updated = await ipc.mergeFanoutBranch(current.sessionId, branchId);
        // Another task is shown now; its own load reads this comparison's merged state when it returns.
        if (get().owner !== owner) {
          set({ mutating: false });
          return updated;
        }
        set({
          session: updated,
          selectedBranchId: pickSelectedBranchId(updated, branchId),
          mutating: false,
          error: null,
        });
        return updated;
      } catch (err) {
        if (get().owner !== owner) {
          logWarn("fanout", "merge_failed_after_task_switch", err);
          set(finishedElsewhere(owner, extractErrorMessage(err), null));
          return null;
        }
        set({
          mutating: false,
          error: extractErrorMessage(err),
        });
        return null;
      }
    },

    async discardSession() {
      const { owner, session: current } = get();
      if (!current) return null;
      if (refusedWhileMutating("discard")) return null;
      set({ mutating: true, error: null, lateError: null });
      try {
        const updated = await ipc.discardFanout(current.sessionId);
        if (get().owner !== owner) {
          set(finishedElsewhere(owner, null, "discarded"));
          return updated;
        }
        set({
          session: null,
          selectedBranchId: null,
          mutating: false,
          error: null,
          outcome: "discarded",
        });
        return updated;
      } catch (err) {
        if (get().owner !== owner) {
          logWarn("fanout", "discard_failed_after_task_switch", err);
          set(finishedElsewhere(owner, extractErrorMessage(err), null));
          return null;
        }
        set({
          mutating: false,
          error: extractErrorMessage(err),
        });
        return null;
      }
    },

    clearError() {
      set({ error: null });
    },
  };
});

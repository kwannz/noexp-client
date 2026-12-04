/**
 * 职责：管理多模型并行对比（Fanout）会话生命周期、分支选中态与跨会话延迟结果回放。
 * 边界与依赖：归属 `features/fanout`；仅依赖 `zustand`、`@/core/bindings`、`@/core/transport` 与 `@/core/log`。
 * 核心不变量：同一时间仅允许一个合并或丢弃变更在途；切换会话后完成的变更结果暂存于 `late` 表，返回原会话时精确呈现。
 */
import { create } from "zustand";
import type { FanoutSessionView } from "@/core/bindings";
import { ipc } from "@/core/transport";
import { logWarn } from "@/core/log";

export type FanoutOutcome = "discarded";

interface LateResult {
  error: unknown;
  outcome: FanoutOutcome | null;
}

interface FanoutStoreState {
  owner: string | null;
  session: FanoutSessionView | null;
  selectedBranchId: string | null;
  loading: boolean;
  starting: boolean;
  mutating: boolean;
  error: unknown;
  outcome: FanoutOutcome | null;
  lateError: unknown;
  late: Record<string, LateResult>;
  loadForConversation: (conversationId: string | null) => Promise<void>;
  refreshSession: (sessionId: string) => Promise<void>;
  startFanout: (conversationId: string, prompt: string, targets: string[]) => Promise<FanoutSessionView | null>;
  selectBranch: (branchId: string) => void;
  mergeSelected: (branchId: string) => Promise<FanoutSessionView | null>;
  discardSession: () => Promise<FanoutSessionView | null>;
  clearError: () => void;
}

function pickSelectedBranchId(session: FanoutSessionView | null, current: string | null): string | null {
  if (!session?.branches.length) return null;
  if (current && session.branches.some((b) => b.branchId === current)) return current;
  return (session.branches.find((b) => b.status === "completed") ?? session.branches[0])?.branchId ?? null;
}

function settle(next: FanoutSessionView | null, current: string | null): {
  session: FanoutSessionView | null;
  selectedBranchId: string | null;
  outcome?: FanoutOutcome;
} {
  if (next?.status === "discarded") return { session: null, selectedBranchId: null, outcome: "discarded" };
  return { session: next, selectedBranchId: pickSelectedBranchId(next, current) };
}

function finishedElsewhere(owner: string | null, error: unknown, outcome: FanoutOutcome | null) {
  return (state: { late: Record<string, LateResult> }) =>
    owner ? { mutating: false, late: { ...state.late, [owner]: { error, outcome } } } : { mutating: false };
}

export const useFanoutStore = create<FanoutStoreState>((set, get) => {
  const refusedWhileMutating = (action: "merge" | "discard"): boolean => {
    if (!get().mutating) return false;
    logWarn("fanout", `${action}_refused_while_mutating`, "another merge or discard is still running");
    return true;
  };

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
        set((state) => ({ session: active, selectedBranchId: pickSelectedBranchId(active, state.selectedBranchId), loading: false }));
      } catch (err) {
        if (get().owner === conversationId) set({ loading: false, error: err });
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
        if (get().owner === owner) set({ error: err });
      }
    },

    async startFanout(conversationId, prompt, targets) {
      set({ owner: conversationId, starting: true, error: null, outcome: null, lateError: null });
      try {
        const created = await ipc.startPromptFanout(conversationId, prompt, targets);
        if (get().owner === conversationId) set({ ...settle(created, null), starting: false, error: null });
        return created;
      } catch (err) {
        if (get().owner === conversationId) set({ starting: false, error: err });
        return null;
      }
    },

    selectBranch: (branchId) => set({ selectedBranchId: branchId }),

    async mergeSelected(branchId) {
      const { owner, session: current } = get();
      if (!current || refusedWhileMutating("merge")) return null;
      set({ mutating: true, error: null, lateError: null });
      try {
        const updated = await ipc.mergeFanoutBranch(current.sessionId, branchId);
        if (get().owner !== owner) { set({ mutating: false }); return updated; }
        set({ session: updated, selectedBranchId: pickSelectedBranchId(updated, branchId), mutating: false, error: null });
        return updated;
      } catch (err) {
        if (get().owner !== owner) {
          logWarn("fanout", "merge_failed_after_task_switch", err);
          set(finishedElsewhere(owner, err, null));
          return null;
        }
        set({ mutating: false, error: err });
        return null;
      }
    },

    async discardSession() {
      const { owner, session: current } = get();
      if (!current || refusedWhileMutating("discard")) return null;
      set({ mutating: true, error: null, lateError: null });
      try {
        const updated = await ipc.discardFanout(current.sessionId);
        if (get().owner !== owner) { set(finishedElsewhere(owner, null, "discarded")); return updated; }
        set({ session: null, selectedBranchId: null, mutating: false, error: null, outcome: "discarded" });
        return updated;
      } catch (err) {
        if (get().owner !== owner) {
          logWarn("fanout", "discard_failed_after_task_switch", err);
          set(finishedElsewhere(owner, err, null));
          return null;
        }
        set({ mutating: false, error: err });
        return null;
      }
    },

    clearError: () => set({ error: null }),
  };
});

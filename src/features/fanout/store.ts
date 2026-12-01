import { create } from "zustand";
import type { FanoutSessionView } from "@/core/bindings";
import { ipc } from "@/core/transport";
import { extractErrorMessage } from "@/ui/utils";

interface FanoutStoreState {
  session: FanoutSessionView | null;
  selectedBranchId: string | null;
  loading: boolean;
  mutating: boolean;
  error: string | null;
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

export const useFanoutStore = create<FanoutStoreState>((set, get) => ({
  session: null,
  selectedBranchId: null,
  loading: false,
  mutating: false,
  error: null,

  async loadForConversation(conversationId) {
    if (!conversationId) {
      set({ session: null, selectedBranchId: null, error: null });
      return;
    }
    set({ loading: true, error: null });
    try {
      const next = await ipc.getFanoutSession({ conversationId });
      const active =
        next && next.status !== "discarded" ? next : null;
      set((state) => ({
        session: active,
        selectedBranchId: pickSelectedBranchId(active, state.selectedBranchId),
        loading: false,
      }));
    } catch (err) {
      set({
        loading: false,
        error: extractErrorMessage(err),
      });
    }
  },

  async refreshSession(sessionId) {
    if (!sessionId) return;
    try {
      const next = await ipc.getFanoutSession({ sessionId });
      set((state) => ({
        session: next,
        selectedBranchId: pickSelectedBranchId(next, state.selectedBranchId),
      }));
    } catch (err) {
      set({ error: extractErrorMessage(err) });
    }
  },

  async startFanout(conversationId, prompt, targets) {
    set({ mutating: true, error: null });
    try {
      const created = await ipc.startPromptFanout(
        conversationId,
        prompt,
        targets,
      );
      set({
        session: created,
        selectedBranchId: pickSelectedBranchId(created, null),
        mutating: false,
        error: null,
      });
      return created;
    } catch (err) {
      set({
        mutating: false,
        error: extractErrorMessage(err),
      });
      return null;
    }
  },

  selectBranch(branchId) {
    set({ selectedBranchId: branchId });
  },

  async mergeSelected(branchId) {
    const current = get().session;
    if (!current) return null;
    set({ mutating: true, error: null });
    try {
      const updated = await ipc.mergeFanoutBranch(current.sessionId, branchId);
      set({
        session: updated,
        selectedBranchId: pickSelectedBranchId(updated, branchId),
        mutating: false,
        error: null,
      });
      return updated;
    } catch (err) {
      set({
        mutating: false,
        error: extractErrorMessage(err),
      });
      return null;
    }
  },

  async discardSession() {
    const current = get().session;
    if (!current) return null;
    set({ mutating: true, error: null });
    try {
      const updated = await ipc.discardFanout(current.sessionId);
      set({
        session: null,
        selectedBranchId: null,
        mutating: false,
        error: null,
      });
      return updated;
    } catch (err) {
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
}));

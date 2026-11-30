import { create } from "zustand";
import type { RunTraceEvent } from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { ipc } from "@/core/transport";

interface DiagnosticsState {
  open: boolean;
  loading: boolean;
  error: string | null;
  selectedRunId: string | null;
  events: RunTraceEvent[];
  openForRun: (runId?: string | null) => Promise<void>;
  close: () => void;
  refresh: (params?: { runId?: string | null; conversationId?: string | null }) => Promise<void>;
}

export const useDiagnosticsStore = create<DiagnosticsState>((set, get) => ({
  open: false,
  loading: false,
  error: null,
  selectedRunId: null,
  events: [],

  openForRun: async (runId = null) => {
    set({ open: true, selectedRunId: runId });
    await get().refresh({ runId });
  },

  close: () => set({ open: false }),

  refresh: async (params) => {
    const runId = params?.runId ?? get().selectedRunId;
    set({ loading: true, error: null });
    try {
      const events = await ipc.getRunTrace({
        runId,
        conversationId: params?.conversationId ?? null,
        limit: 200,
      });
      set({ events, loading: false });
    } catch (err) {
      set({ error: extractErrorMessage(err), loading: false });
    }
  },
}));

import { create } from "zustand";
import type { DiagnoseReport, RunTraceEvent } from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { ipc } from "@/core/transport";

interface DiagnosticsState {
  open: boolean;
  loading: boolean;
  error: string | null;
  selectedRunId: string | null;
  events: RunTraceEvent[];
  diagnoseReport: DiagnoseReport | null;
  diagnoseLoading: boolean;
  diagnoseError: string | null;
  openForRun: (runId?: string | null) => Promise<void>;
  close: () => void;
  refresh: (params?: { runId?: string | null; conversationId?: string | null }) => Promise<void>;
  runDiagnose: () => Promise<void>;
}

export const useDiagnosticsStore = create<DiagnosticsState>((set, get) => ({
  open: false,
  loading: false,
  error: null,
  selectedRunId: null,
  events: [],
  diagnoseReport: null,
  diagnoseLoading: false,
  diagnoseError: null,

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

  runDiagnose: async () => {
    set({ diagnoseLoading: true, diagnoseError: null });
    try {
      const diagnoseReport = await ipc.runDiagnose();
      set({ diagnoseReport, diagnoseLoading: false });
    } catch (err) {
      set({
        diagnoseError: extractErrorMessage(err),
        diagnoseLoading: false,
      });
    }
  },
}));

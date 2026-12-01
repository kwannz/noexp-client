/**
 * Single Source of Truth (M12 #6):
 * Sole owner of run-trace diagnostics events (`events`, `selectedRunId`) and
 * system self-check results (`diagnoseReport`). Drawer visibility is owned by
 * `useLayoutStore`.
 */
import { create } from "zustand";
import type { DiagnoseReport, RunTraceEvent } from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { ipc } from "@/core/transport";

interface DiagnosticsState {
  loading: boolean;
  error: string | null;
  selectedRunId: string | null;
  events: RunTraceEvent[];
  diagnoseReport: DiagnoseReport | null;
  diagnoseLoading: boolean;
  diagnoseError: string | null;
  loadForRun: (runId?: string | null) => Promise<void>;
  refresh: (params?: { runId?: string | null; conversationId?: string | null }) => Promise<void>;
  runDiagnose: () => Promise<void>;
}

export const useDiagnosticsStore = create<DiagnosticsState>((set, get) => ({
  loading: false,
  error: null,
  selectedRunId: null,
  events: [],
  diagnoseReport: null,
  diagnoseLoading: false,
  diagnoseError: null,

  loadForRun: async (runId = null) => {
    set({ selectedRunId: runId });
    await get().refresh({ runId });
  },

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

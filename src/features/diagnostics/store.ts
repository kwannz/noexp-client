/**
 * Single Source of Truth (M12 #6):
 * Sole owner of run-trace diagnostics events (`events`, `selectedRunId`) and
 * system self-check results (`diagnoseReport`). Drawer visibility is owned by
 * `useLayoutStore`.
 */
import { create } from "zustand";
import type { DiagnoseReport, RunTraceEvent } from "@/core/bindings";
import { ipc } from "@/core/transport";

interface DiagnosticsState {
  loading: boolean;
  /** The raw failure, shown through `describeAppError`; null when there is none. */
  error: unknown;
  selectedRunId: string | null;
  selectedConversationId: string | null;
  events: RunTraceEvent[];
  diagnoseReport: DiagnoseReport | null;
  diagnoseLoading: boolean;
  /** The raw failure, shown through `describeAppError`; null when there is none. */
  diagnoseError: unknown;
  loadForRun: (runId?: string | null, conversationId?: string | null) => Promise<void>;
  refresh: () => Promise<void>;
  runDiagnose: () => Promise<void>;
}

export const useDiagnosticsStore = create<DiagnosticsState>((set, get) => ({
  loading: false,
  error: null,
  selectedRunId: null,
  selectedConversationId: null,
  events: [],
  diagnoseReport: null,
  diagnoseLoading: false,
  diagnoseError: null,

  loadForRun: async (runId = null, conversationId = null) => {
    set({ selectedRunId: runId, selectedConversationId: conversationId, events: [] });
    await get().refresh();
  },

  refresh: async () => {
    const { selectedRunId: runId, selectedConversationId: conversationId } = get();
    const stillSelected = () => get().selectedRunId === runId && get().selectedConversationId === conversationId;
    set({ loading: true, error: null });
    try {
      const events = await ipc.getRunTrace({ runId, conversationId, limit: 200 });
      if (stillSelected()) set({ events, loading: false });
    } catch (err) {
      if (stillSelected()) set({ error: err, loading: false });
    }
  },

  runDiagnose: async () => {
    set({ diagnoseLoading: true, diagnoseError: null });
    try {
      const diagnoseReport = await ipc.runDiagnose();
      set({ diagnoseReport, diagnoseLoading: false });
    } catch (err) {
      set({
        diagnoseError: err,
        diagnoseLoading: false,
      });
    }
  },
}));

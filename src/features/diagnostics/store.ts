/**
 * 职责：运行追踪事件流与系统自检（`runDiagnose`）状态库。
 * 边界与依赖：基于 `@/core/createResourceStore` 构建，通过 `@/core/transport` 拉取追踪与自检结果。
 * 核心不变量/约束：并发切换会话或运行 ID 时同时经代际计数器与当前筛选键双重校验，杜绝旧结果覆写。
 */
import type { DiagnoseReport, RunTraceEvent } from "@/core/bindings";
import { createResourceStore } from "@/core/createResourceStore";
import { ipc } from "@/core/transport";

interface DiagnosticsFields {
  selectedRunId: string | null;
  selectedConversationId: string | null;
  events: RunTraceEvent[];
  diagnoseReport: DiagnoseReport | null;
  diagnoseLoading: boolean;
  diagnoseError: unknown;
  loadForRun: (runId?: string | null, conversationId?: string | null) => Promise<void>;
  refresh: () => Promise<void>;
  runDiagnose: () => Promise<void>;
}

export const useDiagnosticsStore = createResourceStore<DiagnosticsFields>(({ set, get, runLoad }) => ({
  selectedRunId: null,
  selectedConversationId: null,
  events: [],
  diagnoseReport: null,
  diagnoseLoading: false,
  diagnoseError: null,

  loadForRun: async (runId = null, conversationId = null) => {
    set((prev) => ({ ...prev, selectedRunId: runId, selectedConversationId: conversationId, events: [] }));
    await get().refresh();
  },

  refresh: () =>
    runLoad(async () => {
      const { selectedRunId: runId, selectedConversationId: conversationId } = get();
      const events = await ipc.getRunTrace({ runId, conversationId, limit: 200 });
      if (get().selectedRunId !== runId || get().selectedConversationId !== conversationId) return;
      return { events };
    }),

  runDiagnose: async () => {
    set((prev) => ({ ...prev, diagnoseLoading: true, diagnoseError: null }));
    try {
      const diagnoseReport = await ipc.runDiagnose();
      set((prev) => ({ ...prev, diagnoseReport, diagnoseLoading: false }));
    } catch (err) {
      set((prev) => ({ ...prev, diagnoseError: err, diagnoseLoading: false }));
    }
  },
}));

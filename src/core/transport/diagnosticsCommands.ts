import type {
  CodeMetricsSnapshot,
  FeedbackReport,
  FeedbackStatus,
  MonitorDashboardSnapshot,
  VersionMilestone,
} from "@/core/bindings";
import type { CommandInvoker } from "@/core/transport/types";

export function createDiagnosticsTransport(callCommand: CommandInvoker) {
  return {
    async submitFeedback(params: {
      title: string;
      description: string;
      errorCode?: string | null;
      sourceFile?: string | null;
      sourceLine?: number | null;
      modulePath?: string | null;
      runId?: string | null;
      conversationId?: string | null;
      tags?: string[];
    }): Promise<FeedbackReport> {
      const args = {
        title: params.title,
        description: params.description,
        errorCode: params.errorCode ?? null,
        sourceFile: params.sourceFile ?? null,
        sourceLine: params.sourceLine ?? null,
        modulePath: params.modulePath ?? null,
        runId: params.runId ?? null,
        conversationId: params.conversationId ?? null,
        tags: params.tags ?? [],
      };
      return callCommand<FeedbackReport>({ cmd: "submit_feedback", args });
    },

    async listFeedback(params?: {
      status?: FeedbackStatus | null;
      tag?: string | null;
      limit?: number | null;
    }): Promise<FeedbackReport[]> {
      return callCommand<FeedbackReport[]>({
        cmd: "list_feedback",
        args: {
          status: params?.status ?? null,
          tag: params?.tag ?? null,
          limit: params?.limit ?? null,
        },
      });
    },

    async updateFeedbackStatus(
      feedbackId: string,
      status: FeedbackStatus,
    ): Promise<FeedbackReport> {
      return callCommand<FeedbackReport>({
        cmd: "update_feedback_status",
        args: { feedbackId, status },
      });
    },

    async getMonitorDashboard(
      windowHours?: number | null,
    ): Promise<MonitorDashboardSnapshot> {
      return callCommand<MonitorDashboardSnapshot>({
        cmd: "get_monitor_dashboard",
        args: { windowHours: windowHours ?? null },
      });
    },

    async getCodeMetrics(): Promise<CodeMetricsSnapshot> {
      return callCommand<CodeMetricsSnapshot>({ cmd: "get_code_metrics" });
    },

    async listVersionMilestones(): Promise<VersionMilestone[]> {
      return callCommand<VersionMilestone[]>({ cmd: "list_version_milestones" });
    },
  };
}

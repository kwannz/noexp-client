import type {
  CodeMetricsSnapshot,
  FeedbackReport,
  MonitorDashboardSnapshot,
  VersionMilestone,
} from "@/core/bindings";
import type {
  CommandArgs as Args,
  CommandInvoker,
  CommandParams,
} from "@/core/transport/types";

export function createDiagnosticsTransport(callCommand: CommandInvoker) {
  return {
    async submitFeedback(
      params: CommandParams<"submit_feedback", "tags">,
    ): Promise<FeedbackReport> {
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

    async listFeedback(params?: Args<"list_feedback">): Promise<FeedbackReport[]> {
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
      feedbackId: Args<"update_feedback_status">["feedbackId"],
      status: Args<"update_feedback_status">["status"],
    ): Promise<FeedbackReport> {
      return callCommand<FeedbackReport>({
        cmd: "update_feedback_status",
        args: { feedbackId, status },
      });
    },

    async getMonitorDashboard(
      windowHours?: Args<"get_monitor_dashboard">["windowHours"],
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

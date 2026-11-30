import type {
  CodeMetricsSnapshot,
  Command,
  Conversation,
  FeedbackReport,
  FeedbackStatus,
  MonitorDashboardSnapshot,
  ScenarioPreset,
  ScheduleJob,
  ScheduleRunRecord,
  TodoItem,
  VersionMilestone,
  WorkTaskItem,
  WorkTaskStatus,
} from "@/core/bindings";

export type CommandInvoker = <T>(
  command: Command,
  tauriArgs?: Record<string, unknown>,
) => Promise<T>;

export function createGoalTransport(callCommand: CommandInvoker) {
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

    async saveSkillPreset(preset: ScenarioPreset): Promise<ScenarioPreset> {
      return callCommand<ScenarioPreset>({
        cmd: "save_skill_preset",
        args: { preset },
      });
    },

    async deleteSkillPreset(presetId: string): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "delete_skill_preset",
        args: { presetId },
      });
    },

    async exportSkillPresets(): Promise<ScenarioPreset[]> {
      return callCommand<ScenarioPreset[]>({ cmd: "export_skill_presets" });
    },

    async importSkillPresets(
      presets: ScenarioPreset[],
    ): Promise<ScenarioPreset[]> {
      return callCommand<ScenarioPreset[]>({
        cmd: "import_skill_presets",
        args: { presets },
      });
    },

    async updateConversationTags(
      conversationId: string,
      tags: string[],
    ): Promise<Conversation> {
      return callCommand<Conversation>({
        cmd: "update_conversation_tags",
        args: { conversationId, tags },
      });
    },

    async listScheduleJobs(): Promise<ScheduleJob[]> {
      return callCommand<ScheduleJob[]>({ cmd: "list_schedule_jobs" });
    },

    async saveScheduleJob(job: ScheduleJob): Promise<ScheduleJob> {
      return callCommand<ScheduleJob>({
        cmd: "save_schedule_job",
        args: { job },
      });
    },

    async deleteScheduleJob(jobId: string): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "delete_schedule_job",
        args: { jobId },
      });
    },

    async toggleScheduleJob(
      jobId: string,
      enabled: boolean,
    ): Promise<ScheduleJob> {
      return callCommand<ScheduleJob>({
        cmd: "toggle_schedule_job",
        args: { jobId, enabled },
      });
    },

    async runScheduleJobNow(jobId: string): Promise<ScheduleRunRecord> {
      return callCommand<ScheduleRunRecord>({
        cmd: "run_schedule_job_now",
        args: { jobId },
      });
    },

    async listScheduleRuns(params?: {
      jobId?: string | null;
      limit?: number | null;
    }): Promise<ScheduleRunRecord[]> {
      return callCommand<ScheduleRunRecord[]>({
        cmd: "list_schedule_runs",
        args: {
          jobId: params?.jobId ?? null,
          limit: params?.limit ?? null,
        },
      });
    },

    async listTodos(params?: {
      includeDone?: boolean | null;
      tag?: string | null;
    }): Promise<TodoItem[]> {
      return callCommand<TodoItem[]>({
        cmd: "list_todos",
        args: {
          includeDone: params?.includeDone ?? null,
          tag: params?.tag ?? null,
        },
      });
    },

    async saveTodo(todo: TodoItem): Promise<TodoItem> {
      return callCommand<TodoItem>({
        cmd: "save_todo",
        args: { todo },
      });
    },

    async deleteTodo(todoId: string): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "delete_todo",
        args: { todoId },
      });
    },

    async listWorkTasks(params?: {
      status?: WorkTaskStatus | null;
      assignedRole?: string | null;
      tag?: string | null;
    }): Promise<WorkTaskItem[]> {
      return callCommand<WorkTaskItem[]>({
        cmd: "list_work_tasks",
        args: {
          status: params?.status ?? null,
          assignedRole: params?.assignedRole ?? null,
          tag: params?.tag ?? null,
        },
      });
    },

    async saveWorkTask(task: WorkTaskItem): Promise<WorkTaskItem> {
      return callCommand<WorkTaskItem>({
        cmd: "save_work_task",
        args: { task },
      });
    },

    async deleteWorkTask(taskId: string): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "delete_work_task",
        args: { taskId },
      });
    },
  };
}

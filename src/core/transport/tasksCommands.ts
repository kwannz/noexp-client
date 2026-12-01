import type {
  ScheduleJob,
  ScheduleRunRecord,
  TodoItem,
  WorkTaskItem,
  WorkTaskStatus,
} from "@/core/bindings";
import type { CommandInvoker } from "@/core/transport/types";

export function createTasksTransport(callCommand: CommandInvoker) {
  return {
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

import type {
  ScheduleJob,
  ScheduleRunRecord,
  TodoItem,
  WorkTaskItem,
} from "@/core/bindings";
import type {
  CommandArgs as Args,
  CommandInvoker,
} from "@/core/transport/types";

export function createTasksTransport(callCommand: CommandInvoker) {
  return {
    async listScheduleJobs(): Promise<ScheduleJob[]> {
      return callCommand<ScheduleJob[]>({ cmd: "list_schedule_jobs" });
    },

    async saveScheduleJob(job: Args<"save_schedule_job">["job"]): Promise<ScheduleJob> {
      return callCommand<ScheduleJob>({
        cmd: "save_schedule_job",
        args: { job },
      });
    },

    async deleteScheduleJob(jobId: Args<"delete_schedule_job">["jobId"]): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "delete_schedule_job",
        args: { jobId },
      });
    },

    async toggleScheduleJob(
      jobId: Args<"toggle_schedule_job">["jobId"],
      enabled: Args<"toggle_schedule_job">["enabled"],
    ): Promise<ScheduleJob> {
      return callCommand<ScheduleJob>({
        cmd: "toggle_schedule_job",
        args: { jobId, enabled },
      });
    },

    async runScheduleJobNow(
      jobId: Args<"run_schedule_job_now">["jobId"],
    ): Promise<ScheduleRunRecord> {
      return callCommand<ScheduleRunRecord>({
        cmd: "run_schedule_job_now",
        args: { jobId },
      });
    },

    async listScheduleRuns(params?: Args<"list_schedule_runs">): Promise<ScheduleRunRecord[]> {
      return callCommand<ScheduleRunRecord[]>({
        cmd: "list_schedule_runs",
        args: {
          jobId: params?.jobId ?? null,
          limit: params?.limit ?? null,
        },
      });
    },

    async listTodos(params?: Args<"list_todos">): Promise<TodoItem[]> {
      return callCommand<TodoItem[]>({
        cmd: "list_todos",
        args: {
          includeDone: params?.includeDone ?? null,
          tag: params?.tag ?? null,
        },
      });
    },

    async saveTodo(todo: Args<"save_todo">["todo"]): Promise<TodoItem> {
      return callCommand<TodoItem>({
        cmd: "save_todo",
        args: { todo },
      });
    },

    async deleteTodo(todoId: Args<"delete_todo">["todoId"]): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "delete_todo",
        args: { todoId },
      });
    },

    async listWorkTasks(params?: Args<"list_work_tasks">): Promise<WorkTaskItem[]> {
      return callCommand<WorkTaskItem[]>({
        cmd: "list_work_tasks",
        args: {
          status: params?.status ?? null,
          assignedRole: params?.assignedRole ?? null,
          tag: params?.tag ?? null,
        },
      });
    },

    async saveWorkTask(task: Args<"save_work_task">["task"]): Promise<WorkTaskItem> {
      return callCommand<WorkTaskItem>({
        cmd: "save_work_task",
        args: { task },
      });
    },

    async deleteWorkTask(taskId: Args<"delete_work_task">["taskId"]): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "delete_work_task",
        args: { taskId },
      });
    },
  };
}

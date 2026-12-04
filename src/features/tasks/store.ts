/**
 * 职责：个人待办（`todos`）与层级工作任务树（`workTasks`）及其筛选/页签状态的唯一状态源。
 * 边界与依赖：基于 `@/core/createResourceStore`，依赖 `@/core/skillsCatalog`、`@/core/transport` 与 `./taskLogic`；抽屉显隐归 `useLayoutStore`。
 * 核心不变量/约束：工作任务写删后重新拉取 `listWorkTasks()` 以保持后端聚合的祖先 `progressPct` 权威一致；并发 `refresh` 受代际守卫保护。
 */
import type { Skill, TodoItem, TodoPriority, WorkTaskItem, WorkTaskStatus } from "@/core/bindings";
import { createResourceStore } from "@/core/createResourceStore";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { ipc } from "@/core/transport";
import { createBlankTodo, expandSkillChecklistToSubtasks } from "@/features/tasks/taskLogic";

interface TasksStoreFields {
  activeTab: "todos" | "work_tasks";
  todos: TodoItem[];
  workTasks: WorkTaskItem[];
  includeDone: boolean;
  todoTagFilter: string | null;
  workTaskStatusFilter: "all" | WorkTaskStatus;
  workTaskRoleFilter: string;
  workTaskTagFilter: string | null;
  setActiveTab: (tab: "todos" | "work_tasks") => void;
  setIncludeDone: (include: boolean) => void;
  setTodoTagFilter: (tag: string | null) => void;
  setWorkTaskStatusFilter: (status: "all" | WorkTaskStatus) => void;
  setWorkTaskRoleFilter: (role: string) => void;
  setWorkTaskTagFilter: (tag: string | null) => void;
  refresh: () => Promise<void>;
  addTodo: (title: string, priority: TodoPriority, tags: string[]) => Promise<TodoItem | null>;
  toggleTodoDone: (todo: TodoItem) => Promise<void>;
  deleteTodo: (todoId: string) => Promise<void>;
  saveWorkTask: (workTask: WorkTaskItem) => Promise<WorkTaskItem | null>;
  updateWorkTaskStatus: (workTask: WorkTaskItem, status: WorkTaskStatus) => Promise<void>;
  deleteWorkTask: (workTaskId: string) => Promise<void>;
  createSubtasksFromSkill: (parentWorkTask: WorkTaskItem, skill: Skill) => Promise<number>;
}

export const useTasksStore = createResourceStore<TasksStoreFields>(({ set, get, runLoad, runSave }) => ({
  activeTab: "todos",
  todos: [],
  workTasks: [],
  includeDone: true,
  todoTagFilter: null,
  workTaskStatusFilter: "all",
  workTaskRoleFilter: "all",
  workTaskTagFilter: null,

  setActiveTab: (activeTab) => set({ activeTab, notice: null }),
  setIncludeDone: (includeDone) => set({ includeDone }),
  setTodoTagFilter: (todoTagFilter) => set({ todoTagFilter }),
  setWorkTaskStatusFilter: (workTaskStatusFilter) => set({ workTaskStatusFilter }),
  setWorkTaskRoleFilter: (workTaskRoleFilter) => set({ workTaskRoleFilter }),
  setWorkTaskTagFilter: (workTaskTagFilter) => set({ workTaskTagFilter }),

  refresh: () =>
    runLoad(async () => {
      const [todos, workTasks] = await Promise.all([
        ipc.listTodos({ includeDone: true }),
        ipc.listWorkTasks(),
        useSkillsCatalog.getState().refresh(),
      ]);
      return { todos, workTasks };
    }),

  addTodo: async (title, priority, tags) => {
    if (!title.trim()) return null;
    return runSave(async () => {
      const saved = await ipc.saveTodo(createBlankTodo(title, priority, tags));
      return {
        result: saved,
        patch: { todos: [saved, ...get().todos.filter((t) => t.id !== saved.id)] },
      };
    }, null);
  },

  toggleTodoDone: async (todo) => {
    set({ error: null });
    try {
      const saved = await ipc.saveTodo({ ...todo, done: !todo.done, updatedAt: new Date().toISOString() });
      set((state) => ({ todos: state.todos.map((t) => (t.id === saved.id ? saved : t)) }));
    } catch (err) {
      set({ error: err });
    }
  },

  deleteTodo: async (todoId) => {
    set({ error: null });
    try {
      if (await ipc.deleteTodo(todoId)) {
        set((state) => ({ todos: state.todos.filter((t) => t.id !== todoId) }));
      }
    } catch (err) {
      set({ error: err });
    }
  },

  saveWorkTask: (workTask) =>
    runSave(async () => {
      const saved = await ipc.saveWorkTask({ ...workTask, updatedAt: new Date().toISOString() });
      const workTasks = await ipc.listWorkTasks();
      return { result: saved, patch: { workTasks }, notice: "saved" };
    }, null),

  updateWorkTaskStatus: async (workTask, status) => {
    const progressPct =
      status === "done"
        ? 100
        : status === "review"
          ? 75
          : status === "in_progress"
            ? Math.max(25, workTask.progressPct)
            : status === "todo"
              ? 0
              : workTask.progressPct;
    await get().saveWorkTask({ ...workTask, status, progressPct });
  },

  deleteWorkTask: (workTaskId) =>
    runSave(async () => {
      await ipc.deleteWorkTask(workTaskId);
      const workTasks = await ipc.listWorkTasks();
      return { result: undefined, patch: { workTasks } };
    }, undefined),

  createSubtasksFromSkill: async (parentWorkTask, skill) => {
    const subtasks = expandSkillChecklistToSubtasks(parentWorkTask, skill);
    if (subtasks.length === 0) return 0;
    return runSave(async () => {
      for (const sub of subtasks) await ipc.saveWorkTask(sub);
      const workTasks = await ipc.listWorkTasks();
      return { result: subtasks.length, patch: { workTasks }, notice: `subtasks:${subtasks.length}` };
    }, 0);
  },
}));

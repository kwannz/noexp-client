/**
 * Single Source of Truth (M12 #6):
 * Sole owner of personal todos (`todos`) and hierarchical work tasks (`workTasks`),
 * and their filter/tab state. Drawer visibility is owned by `useLayoutStore`.
 */
import { create } from "zustand";
import type {
  Skill,
  TodoItem,
  TodoPriority,
  WorkTaskItem,
  WorkTaskStatus,
} from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { ipc } from "@/core/transport";
import {
  createBlankTodo,
  expandSkillChecklistToSubtasks,
} from "@/features/tasks/taskLogic";

interface TasksStoreState {
  activeTab: "todos" | "work_tasks";
  todos: TodoItem[];
  workTasks: WorkTaskItem[];
  loading: boolean;
  saving: boolean;
  error: string | null;
  notice: string | null;
  includeDone: boolean;
  todoTagFilter: string | null;
  workTaskStatusFilter: "all" | WorkTaskStatus;
  workTaskRoleFilter: string;
  workTaskTagFilter: string | null;

  clearFeedback: () => void;
  setActiveTab: (tab: "todos" | "work_tasks") => void;
  setIncludeDone: (include: boolean) => void;
  setTodoTagFilter: (tag: string | null) => void;
  setWorkTaskStatusFilter: (status: "all" | WorkTaskStatus) => void;
  setWorkTaskRoleFilter: (role: string) => void;
  setWorkTaskTagFilter: (tag: string | null) => void;
  refresh: () => Promise<void>;
  addTodo: (
    title: string,
    priority: TodoPriority,
    tags: string[],
  ) => Promise<TodoItem | null>;
  toggleTodoDone: (todo: TodoItem) => Promise<void>;
  deleteTodo: (todoId: string) => Promise<void>;
  saveWorkTask: (workTask: WorkTaskItem) => Promise<WorkTaskItem | null>;
  updateWorkTaskStatus: (
    workTask: WorkTaskItem,
    status: WorkTaskStatus,
  ) => Promise<void>;
  deleteWorkTask: (workTaskId: string) => Promise<void>;
  createSubtasksFromSkill: (
    parentWorkTask: WorkTaskItem,
    skill: Skill,
  ) => Promise<number>;
}

export const useTasksStore = create<TasksStoreState>((set, get) => ({
  activeTab: "todos",
  todos: [],
  workTasks: [],
  loading: false,
  saving: false,
  error: null,
  notice: null,
  includeDone: true,
  todoTagFilter: null,
  workTaskStatusFilter: "all",
  workTaskRoleFilter: "all",
  workTaskTagFilter: null,

  clearFeedback: () => set({ error: null, notice: null }),

  setActiveTab: (activeTab) => set({ activeTab, notice: null }),
  setIncludeDone: (includeDone) => set({ includeDone }),
  setTodoTagFilter: (todoTagFilter) => set({ todoTagFilter }),
  setWorkTaskStatusFilter: (workTaskStatusFilter) =>
    set({ workTaskStatusFilter }),
  setWorkTaskRoleFilter: (workTaskRoleFilter) => set({ workTaskRoleFilter }),
  setWorkTaskTagFilter: (workTaskTagFilter) => set({ workTaskTagFilter }),

  refresh: async () => {
    set({ loading: true, error: null });
    try {
      const [todos, workTasks] = await Promise.all([
        ipc.listTodos({ includeDone: true }),
        ipc.listWorkTasks(),
        useSkillsCatalog.getState().refresh(),
      ]);
      set({ todos, workTasks, loading: false });
    } catch (err) {
      set({ error: extractErrorMessage(err), loading: false });
    }
  },

  addTodo: async (title, priority, tags) => {
    if (!title.trim()) return null;
    set({ saving: true, error: null, notice: null });
    try {
      const saved = await ipc.saveTodo(createBlankTodo(title, priority, tags));
      set((state) => ({
        saving: false,
        todos: [saved, ...state.todos.filter((t) => t.id !== saved.id)],
      }));
      return saved;
    } catch (err) {
      set({ saving: false, error: extractErrorMessage(err) });
      return null;
    }
  },

  toggleTodoDone: async (todo) => {
    set({ error: null });
    try {
      const saved = await ipc.saveTodo({
        ...todo,
        done: !todo.done,
        updatedAt: new Date().toISOString(),
      });
      set((state) => ({
        todos: state.todos.map((t) => (t.id === saved.id ? saved : t)),
      }));
    } catch (err) {
      set({ error: extractErrorMessage(err) });
    }
  },

  deleteTodo: async (todoId) => {
    set({ error: null });
    try {
      const ok = await ipc.deleteTodo(todoId);
      if (ok) {
        set((state) => ({
          todos: state.todos.filter((t) => t.id !== todoId),
        }));
      }
    } catch (err) {
      set({ error: extractErrorMessage(err) });
    }
  },

  saveWorkTask: async (workTask) => {
    set({ saving: true, error: null, notice: null });
    try {
      const saved = await ipc.saveWorkTask({
        ...workTask,
        updatedAt: new Date().toISOString(),
      });
      // Re-fetch work tasks so backend-computed ancestor progressPct stays authoritative
      const allWorkTasks = await ipc.listWorkTasks();
      set({ saving: false, workTasks: allWorkTasks, notice: "saved" });
      return saved;
    } catch (err) {
      set({ saving: false, error: extractErrorMessage(err) });
      return null;
    }
  },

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

  deleteWorkTask: async (workTaskId) => {
    set({ saving: true, error: null });
    try {
      await ipc.deleteWorkTask(workTaskId);
      const allWorkTasks = await ipc.listWorkTasks();
      set({ saving: false, workTasks: allWorkTasks });
    } catch (err) {
      set({ saving: false, error: extractErrorMessage(err) });
    }
  },

  createSubtasksFromSkill: async (parentWorkTask, skill) => {
    const subtasks = expandSkillChecklistToSubtasks(parentWorkTask, skill);
    if (subtasks.length === 0) return 0;
    set({ saving: true, error: null, notice: null });
    try {
      for (const sub of subtasks) {
        await ipc.saveWorkTask(sub);
      }
      const allWorkTasks = await ipc.listWorkTasks();
      set({
        saving: false,
        workTasks: allWorkTasks,
        notice: `subtasks:${subtasks.length}`,
      });
      return subtasks.length;
    } catch (err) {
      set({ saving: false, error: extractErrorMessage(err) });
      return 0;
    }
  },
}));

import { create } from "zustand";
import type {
  ScenarioPreset,
  TodoItem,
  TodoPriority,
  WorkTaskItem,
  WorkTaskStatus,
} from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { ipc } from "@/core/transport";
import {
  createBlankTodo,
  expandSkillChecklistToSubtasks,
} from "@/features/tasks/taskLogic";

interface TasksStoreState {
  open: boolean;
  activeTab: "todos" | "tasks";
  todos: TodoItem[];
  tasks: WorkTaskItem[];
  skills: ScenarioPreset[];
  loading: boolean;
  saving: boolean;
  error: string | null;
  notice: string | null;
  includeDone: boolean;
  todoTagFilter: string | null;
  taskStatusFilter: "all" | WorkTaskStatus;
  taskRoleFilter: string;
  taskTagFilter: string | null;

  openDrawer: (tab?: "todos" | "tasks") => Promise<void>;
  close: () => void;
  setActiveTab: (tab: "todos" | "tasks") => void;
  setIncludeDone: (include: boolean) => void;
  setTodoTagFilter: (tag: string | null) => void;
  setTaskStatusFilter: (status: "all" | WorkTaskStatus) => void;
  setTaskRoleFilter: (role: string) => void;
  setTaskTagFilter: (tag: string | null) => void;
  refresh: () => Promise<void>;
  addTodo: (
    title: string,
    priority: TodoPriority,
    tags: string[],
  ) => Promise<TodoItem | null>;
  toggleTodoDone: (todo: TodoItem) => Promise<void>;
  deleteTodo: (todoId: string) => Promise<void>;
  saveTask: (task: WorkTaskItem) => Promise<WorkTaskItem | null>;
  updateTaskStatus: (
    task: WorkTaskItem,
    status: WorkTaskStatus,
  ) => Promise<void>;
  deleteTask: (taskId: string) => Promise<void>;
  createSubtasksFromSkill: (
    parentTask: WorkTaskItem,
    skill: ScenarioPreset,
  ) => Promise<number>;
}

export const useTasksStore = create<TasksStoreState>((set, get) => ({
  open: false,
  activeTab: "todos",
  todos: [],
  tasks: [],
  skills: [],
  loading: false,
  saving: false,
  error: null,
  notice: null,
  includeDone: true,
  todoTagFilter: null,
  taskStatusFilter: "all",
  taskRoleFilter: "all",
  taskTagFilter: null,

  openDrawer: async (tab) => {
    set((state) => ({
      open: true,
      activeTab: tab ?? state.activeTab,
      error: null,
      notice: null,
    }));
    await get().refresh();
  },

  close: () => set({ open: false }),

  setActiveTab: (activeTab) => set({ activeTab, notice: null }),
  setIncludeDone: (includeDone) => set({ includeDone }),
  setTodoTagFilter: (todoTagFilter) => set({ todoTagFilter }),
  setTaskStatusFilter: (taskStatusFilter) => set({ taskStatusFilter }),
  setTaskRoleFilter: (taskRoleFilter) => set({ taskRoleFilter }),
  setTaskTagFilter: (taskTagFilter) => set({ taskTagFilter }),

  refresh: async () => {
    set({ loading: true, error: null });
    try {
      const [todos, tasks, skills] = await Promise.all([
        ipc.listTodos({ includeDone: true }),
        ipc.listWorkTasks(),
        ipc.listPresets(),
      ]);
      set({ todos, tasks, skills, loading: false });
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

  saveTask: async (task) => {
    set({ saving: true, error: null, notice: null });
    try {
      const saved = await ipc.saveWorkTask({
        ...task,
        updatedAt: new Date().toISOString(),
      });
      // Re-fetch tasks so backend-computed ancestor progressPct stays authoritative
      const allTasks = await ipc.listWorkTasks();
      set({ saving: false, tasks: allTasks, notice: "saved" });
      return saved;
    } catch (err) {
      set({ saving: false, error: extractErrorMessage(err) });
      return null;
    }
  },

  updateTaskStatus: async (task, status) => {
    const progressPct =
      status === "done"
        ? 100
        : status === "review"
          ? 75
          : status === "in_progress"
            ? Math.max(25, task.progressPct)
            : status === "todo"
              ? 0
              : task.progressPct;
    await get().saveTask({ ...task, status, progressPct });
  },

  deleteTask: async (taskId) => {
    set({ saving: true, error: null });
    try {
      await ipc.deleteWorkTask(taskId);
      const allTasks = await ipc.listWorkTasks();
      set({ saving: false, tasks: allTasks });
    } catch (err) {
      set({ saving: false, error: extractErrorMessage(err) });
    }
  },

  createSubtasksFromSkill: async (parentTask, skill) => {
    const subtasks = expandSkillChecklistToSubtasks(parentTask, skill);
    if (subtasks.length === 0) return 0;
    set({ saving: true, error: null, notice: null });
    try {
      for (const sub of subtasks) {
        await ipc.saveWorkTask(sub);
      }
      const allTasks = await ipc.listWorkTasks();
      set({
        saving: false,
        tasks: allTasks,
        notice: `subtasks:${subtasks.length}`,
      });
      return subtasks.length;
    } catch (err) {
      set({ saving: false, error: extractErrorMessage(err) });
      return 0;
    }
  },
}));

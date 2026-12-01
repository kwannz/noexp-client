/**
 * Single Source of Truth (M12 #6):
 * Sole owner of live background task statuses (`tasks`) and per-conversation
 * Plan-First workflow state (`workflowByConversation`). Drawer visibility is
 * owned by `useLayoutStore`.
 */
import { create } from "zustand";
import type {
  BackgroundTaskInfo,
  BackgroundTaskStatus,
  WorkflowPlanStep,
  WorkflowStage,
  WorkflowState,
} from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { ipc } from "@/core/transport";

export const WORKFLOW_PROGRESS_STAGES: readonly WorkflowStage[] = [
  "plan",
  "awaiting_approval",
  "execute",
  "verify",
  "completed",
];

const ACTIVE_TASK_STATUSES: ReadonlySet<BackgroundTaskStatus> = new Set([
  "queued",
  "running",
  "awaiting_approval",
]);

export function isTaskActive(status: BackgroundTaskStatus): boolean {
  return ACTIVE_TASK_STATUSES.has(status);
}

/**
 * Pure upsert for live `background:task_updated` events, sorting active tasks first
 * and most-recently-updated first within each group.
 */
export function upsertBackgroundTask(
  tasks: readonly BackgroundTaskInfo[],
  incoming: BackgroundTaskInfo,
  maxItems = 80,
): BackgroundTaskInfo[] {
  const withoutOld = tasks.filter((t) => t.taskId !== incoming.taskId);
  const merged = [incoming, ...withoutOld];
  merged.sort((a, b) => {
    const aActive = isTaskActive(a.status) ? 0 : 1;
    const bActive = isTaskActive(b.status) ? 0 : 1;
    if (aActive !== bActive) return aActive - bActive;
    return b.updatedAt.localeCompare(a.updatedAt);
  });
  return merged.slice(0, maxItems);
}

export function partitionBackgroundTasks(
  tasks: readonly BackgroundTaskInfo[],
): {
  active: BackgroundTaskInfo[];
  recent: BackgroundTaskInfo[];
} {
  const active: BackgroundTaskInfo[] = [];
  const recent: BackgroundTaskInfo[] = [];
  for (const task of tasks) {
    if (isTaskActive(task.status)) {
      active.push(task);
    } else {
      recent.push(task);
    }
  }
  return { active, recent };
}

export function formatTaskDuration(
  startedAt: string,
  updatedAt: string,
  nowMs?: number,
  active = false,
): string {
  const startMs = Date.parse(startedAt);
  if (!Number.isFinite(startMs)) return "0s";
  const endMs = active
    ? (nowMs ?? Date.now())
    : Date.parse(updatedAt) || (nowMs ?? Date.now());
  const secs = Math.max(0, Math.floor((endMs - startMs) / 1000));
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return `${mins}m ${rem}s`;
}

export function createWorkflowStep(
  title: string,
  verifyCmd?: string | null,
): WorkflowPlanStep | null {
  const trimmed = title.trim();
  if (!trimmed) return null;
  const cmd = verifyCmd?.trim() || null;
  const id =
    typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
      ? `step-${crypto.randomUUID().slice(0, 8)}`
      : `step-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
  return {
    id,
    title: trimmed,
    done: false,
    verifyCmd: cmd,
  };
}

export function createEmptyWorkflowState(conversationId: string): WorkflowState {
  return {
    conversationId,
    stage: "plan",
    summary: "",
    steps: [],
    groundingWarnings: [],
    readFiles: [],
    verifiedCommands: [],
    updatedAt: new Date().toISOString(),
  };
}

export function getWorkflowStageIndex(stage: WorkflowStage): number {
  return WORKFLOW_PROGRESS_STAGES.indexOf(stage);
}

/**
 * Builds the `WorkflowState` payload to persist from the local drawer draft.
 * Resets terminal stages (`completed` / `cancelled`) back to `plan` so users can start a fresh round.
 */
export function buildWorkflowPlanPayload(
  activeWorkflow: WorkflowState | null,
  conversationId: string,
  summaryDraft: string,
  stepsDraft: readonly WorkflowPlanStep[],
): WorkflowState {
  const base = activeWorkflow ?? createEmptyWorkflowState(conversationId);
  const nextStage: WorkflowStage =
    base.stage === "completed" || base.stage === "cancelled"
      ? "plan"
      : base.stage;
  return {
    ...base,
    conversationId,
    stage: nextStage,
    summary: summaryDraft.trim(),
    steps: [...stepsDraft],
    updatedAt: new Date().toISOString(),
  };
}

export function isWorkflowDraftDirty(
  activeWorkflow: WorkflowState | null,
  summaryDraft: string,
  stepsDraft: readonly WorkflowPlanStep[],
): boolean {
  const trimmedSummary = summaryDraft.trim();
  if (!activeWorkflow) {
    return trimmedSummary.length > 0 || stepsDraft.length > 0;
  }
  if (activeWorkflow.summary.trim() !== trimmedSummary) return true;
  if (activeWorkflow.steps.length !== stepsDraft.length) return true;
  return activeWorkflow.steps.some((existing, idx) => {
    const next = stepsDraft[idx];
    return (
      !next ||
      existing.id !== next.id ||
      existing.title !== next.title ||
      existing.done !== next.done ||
      (existing.verifyCmd ?? null) !== (next.verifyCmd ?? null)
    );
  });
}

interface WorkflowStoreState {
  tasks: BackgroundTaskInfo[];
  workflowByConversation: Record<string, WorkflowState>;
  loadingTasks: boolean;
  loadingWorkflow: boolean;
  mutating: boolean;
  cancellingTaskId: string | null;
  error: string | null;

  refreshTasks: () => Promise<BackgroundTaskInfo[]>;
  cancelTask: (taskId: string) => Promise<boolean>;
  refreshWorkflow: (conversationId: string) => Promise<WorkflowState | null>;
  saveWorkflowPlan: (state: WorkflowState) => Promise<WorkflowState | null>;
  approveWorkflowPlan: (conversationId: string) => Promise<WorkflowState | null>;
  advanceWorkflowStage: (
    conversationId: string,
    stage: WorkflowStage,
  ) => Promise<WorkflowState | null>;
  subscribeBackgroundTasks: () => Promise<() => void>;
  clearError: () => void;
}

export const useWorkflowStore = create<WorkflowStoreState>((set) => ({
  tasks: [],
  workflowByConversation: {},
  loadingTasks: false,
  loadingWorkflow: false,
  mutating: false,
  cancellingTaskId: null,
  error: null,

  clearError() {
    set({ error: null });
  },

  async refreshTasks() {
    set({ loadingTasks: true, error: null });
    try {
      const list = await ipc.listBackgroundTasks();
      const sorted = [...list].sort((a, b) => {
        const aActive = isTaskActive(a.status) ? 0 : 1;
        const bActive = isTaskActive(b.status) ? 0 : 1;
        if (aActive !== bActive) return aActive - bActive;
        return b.updatedAt.localeCompare(a.updatedAt);
      });
      set({ tasks: sorted, loadingTasks: false });
      return sorted;
    } catch (err) {
      set({ loadingTasks: false, error: extractErrorMessage(err) });
      return [];
    }
  },

  async cancelTask(taskId) {
    if (!taskId) return false;
    set({ cancellingTaskId: taskId, error: null });
    try {
      const ok = await ipc.cancelBackgroundTask(taskId);
      set((state) => ({
        cancellingTaskId:
          state.cancellingTaskId === taskId ? null : state.cancellingTaskId,
      }));
      return ok;
    } catch (err) {
      set((state) => ({
        error: extractErrorMessage(err),
        cancellingTaskId:
          state.cancellingTaskId === taskId ? null : state.cancellingTaskId,
      }));
      return false;
    }
  },

  async refreshWorkflow(conversationId) {
    if (!conversationId) return null;
    set({ loadingWorkflow: true, error: null });
    try {
      const wf = await ipc.getWorkflowState(conversationId);
      set((state) => ({
        workflowByConversation: {
          ...state.workflowByConversation,
          [conversationId]: wf,
        },
        loadingWorkflow: false,
      }));
      return wf;
    } catch (err) {
      set({ loadingWorkflow: false, error: extractErrorMessage(err) });
      return null;
    }
  },

  async saveWorkflowPlan(nextState) {
    set({ mutating: true, error: null });
    try {
      const saved = await ipc.saveWorkflowPlan(nextState);
      set((state) => ({
        workflowByConversation: {
          ...state.workflowByConversation,
          [saved.conversationId]: saved,
        },
        mutating: false,
      }));
      return saved;
    } catch (err) {
      set({ mutating: false, error: extractErrorMessage(err) });
      return null;
    }
  },

  async approveWorkflowPlan(conversationId) {
    if (!conversationId) return null;
    set({ mutating: true, error: null });
    try {
      const updated = await ipc.approveWorkflowPlan(conversationId);
      set((state) => ({
        workflowByConversation: {
          ...state.workflowByConversation,
          [conversationId]: updated,
        },
        mutating: false,
      }));
      return updated;
    } catch (err) {
      set({ mutating: false, error: extractErrorMessage(err) });
      return null;
    }
  },

  async advanceWorkflowStage(conversationId, stage) {
    if (!conversationId) return null;
    set({ mutating: true, error: null });
    try {
      const updated = await ipc.advanceWorkflowStage(conversationId, stage);
      set((state) => ({
        workflowByConversation: {
          ...state.workflowByConversation,
          [conversationId]: updated,
        },
        mutating: false,
      }));
      return updated;
    } catch (err) {
      set({ mutating: false, error: extractErrorMessage(err) });
      return null;
    }
  },

  async subscribeBackgroundTasks() {
    try {
      const unlisten = await ipc.listen("background:task_updated", (task) => {
        set((state) => ({
          tasks: upsertBackgroundTask(state.tasks, task),
        }));
      });
      return unlisten;
    } catch (err) {
      set({ error: extractErrorMessage(err) });
      return () => {};
    }
  },
}));

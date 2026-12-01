/**
 * Single Source of Truth (M12 #6):
 * Sole owner of live background job statuses (`backgroundJobs`) and per-conversation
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

const ACTIVE_BACKGROUND_JOB_STATUSES: ReadonlySet<BackgroundTaskStatus> = new Set([
  "queued",
  "running",
  "awaiting_approval",
]);

export function isBackgroundJobActive(status: BackgroundTaskStatus): boolean {
  return ACTIVE_BACKGROUND_JOB_STATUSES.has(status);
}

/**
 * Pure upsert for live `background:task_updated` events, sorting active background jobs first
 * and most-recently-updated first within each group.
 */
export function upsertBackgroundJob(
  backgroundJobs: readonly BackgroundTaskInfo[],
  incoming: BackgroundTaskInfo,
  maxItems = 80,
): BackgroundTaskInfo[] {
  const withoutOld = backgroundJobs.filter((j) => j.taskId !== incoming.taskId);
  const merged = [incoming, ...withoutOld];
  merged.sort((a, b) => {
    const aActive = isBackgroundJobActive(a.status) ? 0 : 1;
    const bActive = isBackgroundJobActive(b.status) ? 0 : 1;
    if (aActive !== bActive) return aActive - bActive;
    return b.updatedAt.localeCompare(a.updatedAt);
  });
  return merged.slice(0, maxItems);
}

export function partitionBackgroundJobs(
  backgroundJobs: readonly BackgroundTaskInfo[],
): {
  active: BackgroundTaskInfo[];
  recent: BackgroundTaskInfo[];
} {
  const active: BackgroundTaskInfo[] = [];
  const recent: BackgroundTaskInfo[] = [];
  for (const job of backgroundJobs) {
    if (isBackgroundJobActive(job.status)) {
      active.push(job);
    } else {
      recent.push(job);
    }
  }
  return { active, recent };
}

export function formatBackgroundJobDuration(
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
    detail: "",
    files: [],
    commands: cmd ? [cmd] : [],
    risk: "low",
    evidence: null,
  };
}

export function createEmptyWorkflowState(conversationId: string): WorkflowState {
  return {
    conversationId,
    stage: "plan",
    summary: "",
    steps: [],
    verification: [],
    openQuestions: [],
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
  backgroundJobs: BackgroundTaskInfo[];
  workflowByConversation: Record<string, WorkflowState>;
  loadingBackgroundJobs: boolean;
  loadingWorkflow: boolean;
  mutating: boolean;
  cancellingBackgroundJobId: string | null;
  error: string | null;

  refreshBackgroundJobs: () => Promise<BackgroundTaskInfo[]>;
  cancelBackgroundJob: (jobId: string) => Promise<boolean>;
  refreshWorkflow: (conversationId: string) => Promise<WorkflowState | null>;
  saveWorkflowPlan: (state: WorkflowState) => Promise<WorkflowState | null>;
  approveWorkflowPlan: (conversationId: string) => Promise<WorkflowState | null>;
  advanceWorkflowStage: (
    conversationId: string,
    stage: WorkflowStage,
  ) => Promise<WorkflowState | null>;
  subscribeBackgroundJobs: () => Promise<() => void>;
  clearError: () => void;
}

export const useWorkflowStore = create<WorkflowStoreState>((set) => ({
  backgroundJobs: [],
  workflowByConversation: {},
  loadingBackgroundJobs: false,
  loadingWorkflow: false,
  mutating: false,
  cancellingBackgroundJobId: null,
  error: null,

  clearError() {
    set({ error: null });
  },

  async refreshBackgroundJobs() {
    set({ loadingBackgroundJobs: true, error: null });
    try {
      const list = await ipc.listBackgroundTasks();
      const sorted = [...list].sort((a, b) => {
        const aActive = isBackgroundJobActive(a.status) ? 0 : 1;
        const bActive = isBackgroundJobActive(b.status) ? 0 : 1;
        if (aActive !== bActive) return aActive - bActive;
        return b.updatedAt.localeCompare(a.updatedAt);
      });
      set({ backgroundJobs: sorted, loadingBackgroundJobs: false });
      return sorted;
    } catch (err) {
      set({ loadingBackgroundJobs: false, error: extractErrorMessage(err) });
      return [];
    }
  },

  async cancelBackgroundJob(jobId) {
    if (!jobId) return false;
    set({ cancellingBackgroundJobId: jobId, error: null });
    try {
      const ok = await ipc.cancelBackgroundTask(jobId);
      set((state) => ({
        cancellingBackgroundJobId:
          state.cancellingBackgroundJobId === jobId
            ? null
            : state.cancellingBackgroundJobId,
      }));
      return ok;
    } catch (err) {
      set((state) => ({
        error: extractErrorMessage(err),
        cancellingBackgroundJobId:
          state.cancellingBackgroundJobId === jobId
            ? null
            : state.cancellingBackgroundJobId,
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

  async subscribeBackgroundJobs() {
    try {
      const unlisten = await ipc.listen("background:task_updated", (job) => {
        set((state) => ({
          backgroundJobs: upsertBackgroundJob(state.backgroundJobs, job),
        }));
      });
      return unlisten;
    } catch (err) {
      set({ error: extractErrorMessage(err) });
      return () => {};
    }
  },
}));

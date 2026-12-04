/**
 * 职责：后台任务实时状态流（`backgroundJobs`）与会话级 Plan-First 五阶段工作流状态（`workflowByConversation`）的唯一状态源。
 * 边界与依赖：依赖 `zustand`、`@/core/{bindings,randomId,runStore,transport}`；抽屉显隐归 `useLayoutStore`。
 * 核心不变量/约束：审批与启动执行严格绑定 `plan.updatedAt` 乐观版本；启动已批计划立即向 `useRunStore` 登记 `onSendResponse` 以确保首帧前即可中止。
 */
import { create } from "zustand";
import type {
  BackgroundTaskInfo,
  BackgroundTaskStatus,
  WorkflowPlanStep,
  WorkflowStage,
  WorkflowState,
} from "@/core/bindings";
import { randomUuid } from "@/core/randomId";
import { useRunStore } from "@/core/runStore";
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

function compareJobs(a: BackgroundTaskInfo, b: BackgroundTaskInfo): number {
  const aActive = isBackgroundJobActive(a.status) ? 0 : 1;
  const bActive = isBackgroundJobActive(b.status) ? 0 : 1;
  return aActive !== bActive ? aActive - bActive : b.updatedAt.localeCompare(a.updatedAt);
}

export function upsertBackgroundJob(
  backgroundJobs: readonly BackgroundTaskInfo[],
  incoming: BackgroundTaskInfo,
  maxItems = 80,
): BackgroundTaskInfo[] {
  return [incoming, ...backgroundJobs.filter((j) => j.taskId !== incoming.taskId)].sort(compareJobs).slice(0, maxItems);
}

export function partitionBackgroundJobs(backgroundJobs: readonly BackgroundTaskInfo[]): {
  active: BackgroundTaskInfo[];
  recent: BackgroundTaskInfo[];
} {
  const active: BackgroundTaskInfo[] = [];
  const recent: BackgroundTaskInfo[] = [];
  for (const job of backgroundJobs) {
    if (isBackgroundJobActive(job.status)) active.push(job);
    else recent.push(job);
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
  const endMs = active ? (nowMs ?? Date.now()) : Date.parse(updatedAt) || (nowMs ?? Date.now());
  const secs = Math.max(0, Math.floor((endMs - startMs) / 1000));
  return secs < 60 ? `${secs}s` : `${Math.floor(secs / 60)}m ${secs % 60}s`;
}

export function createWorkflowStep(title: string, verifyCmd?: string | null): WorkflowPlanStep | null {
  const trimmed = title.trim();
  if (!trimmed) return null;
  const cmd = verifyCmd?.trim() || null;
  return {
    id: `step-${randomUuid().slice(0, 8)}`,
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
  return WORKFLOW_PROGRESS_STAGES.indexOf(stage === "dispatched" ? "execute" : stage);
}

export function buildWorkflowPlanPayload(
  activeWorkflow: WorkflowState | null,
  conversationId: string,
  summaryDraft: string,
  stepsDraft: readonly WorkflowPlanStep[],
): WorkflowState {
  const base = activeWorkflow ?? createEmptyWorkflowState(conversationId);
  return {
    ...base,
    conversationId,
    stage: base.stage === "completed" || base.stage === "cancelled" ? "plan" : base.stage,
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
  if (!activeWorkflow) return trimmedSummary.length > 0 || stepsDraft.length > 0;
  if (activeWorkflow.summary.trim() !== trimmedSummary || activeWorkflow.steps.length !== stepsDraft.length) return true;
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
  error: unknown;
  refreshBackgroundJobs: () => Promise<BackgroundTaskInfo[]>;
  cancelBackgroundJob: (jobId: string) => Promise<boolean>;
  refreshWorkflow: (conversationId: string) => Promise<WorkflowState | null>;
  saveWorkflowPlan: (state: WorkflowState) => Promise<WorkflowState | null>;
  approveWorkflowPlan: (plan: WorkflowState) => Promise<WorkflowState | null>;
  runApprovedWorkflow: (plan: WorkflowState) => Promise<WorkflowState | null>;
  advanceWorkflowStage: (conversationId: string, stage: WorkflowStage) => Promise<WorkflowState | null>;
  subscribeBackgroundJobs: () => Promise<() => void>;
  clearError: () => void;
}

export const useWorkflowStore = create<WorkflowStoreState>((set, get) => {
  const runMutation = async (conversationId: string, op: () => Promise<WorkflowState>): Promise<WorkflowState | null> => {
    set({ mutating: true, error: null });
    try {
      const updated = await op();
      set((state) => ({
        workflowByConversation: { ...state.workflowByConversation, [conversationId]: updated },
        mutating: false,
      }));
      return updated;
    } catch (err) {
      set({ mutating: false, error: err });
      return null;
    }
  };

  return {
    backgroundJobs: [],
    workflowByConversation: {},
    loadingBackgroundJobs: false,
    loadingWorkflow: false,
    mutating: false,
    cancellingBackgroundJobId: null,
    error: null,
    clearError: () => set({ error: null }),

    async refreshBackgroundJobs() {
      set({ loadingBackgroundJobs: true, error: null });
      try {
        const sorted = [...(await ipc.listBackgroundTasks())].sort(compareJobs);
        set({ backgroundJobs: sorted, loadingBackgroundJobs: false });
        return sorted;
      } catch (err) {
        set({ loadingBackgroundJobs: false, error: err });
        return [];
      }
    },

    async cancelBackgroundJob(jobId) {
      if (!jobId) return false;
      set({ cancellingBackgroundJobId: jobId, error: null });
      try {
        const ok = await ipc.cancelBackgroundTask(jobId);
        set((s) => ({ cancellingBackgroundJobId: s.cancellingBackgroundJobId === jobId ? null : s.cancellingBackgroundJobId }));
        return ok;
      } catch (err) {
        set((s) => ({
          error: err,
          cancellingBackgroundJobId: s.cancellingBackgroundJobId === jobId ? null : s.cancellingBackgroundJobId,
        }));
        return false;
      }
    },

    async refreshWorkflow(conversationId) {
      if (!conversationId) return null;
      set({ loadingWorkflow: true, error: null });
      try {
        const wf = await ipc.getWorkflowState(conversationId);
        set((s) => ({ workflowByConversation: { ...s.workflowByConversation, [conversationId]: wf }, loadingWorkflow: false }));
        return wf;
      } catch (err) {
        set({ loadingWorkflow: false, error: err });
        return null;
      }
    },

    saveWorkflowPlan: (nextState) => runMutation(nextState.conversationId, () => ipc.saveWorkflowPlan(nextState)),
    approveWorkflowPlan: (plan) =>
      runMutation(plan.conversationId, () => ipc.approveWorkflowPlan(plan.conversationId, plan.updatedAt)),
    advanceWorkflowStage: (conversationId, stage) =>
      conversationId ? runMutation(conversationId, () => ipc.advanceWorkflowStage(conversationId, stage)) : Promise.resolve(null),

    async runApprovedWorkflow(plan) {
      if (get().mutating) return null;
      const { conversationId } = plan;
      set({ mutating: true, error: null });
      try {
        const run = await ipc.runApprovedWorkflow(conversationId, plan.updatedAt);
        useRunStore.getState().onSendResponse({
          runId: run.runId,
          conversationId,
          assistantMessageId: run.assistantMessageId,
        });
        const updated = await ipc.getWorkflowState(conversationId);
        set((s) => ({ workflowByConversation: { ...s.workflowByConversation, [conversationId]: updated }, mutating: false }));
        return updated;
      } catch (err) {
        set({ mutating: false, error: err });
        await get().refreshWorkflow(conversationId);
        set({ error: err });
        return null;
      }
    },

    async subscribeBackgroundJobs() {
      try {
        return await ipc.listen("background:task_updated", (job) => {
          set((s) => ({ backgroundJobs: upsertBackgroundJob(s.backgroundJobs, job) }));
        });
      } catch (err) {
        set({ error: err });
        return () => {};
      }
    },
  };
});

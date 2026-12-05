/**
 * 职责：后台任务实时状态流（`backgroundJobs`）与会话级 Plan-First 五阶段工作流状态（`workflowByConversation`）的唯一状态源。
 * 边界与依赖：依赖公共传输、快照读取与运行状态；抽屉显隐归 `useLayoutStore`。
 * 核心不变量：审批绑定请求时的修订；等待本会话变更后重读状态，失败可见；旧快照不能回退实时状态。
 */
import { create } from "zustand";
import type {
  BackgroundTaskInfo, BackgroundTaskStatus, WorkflowPlanStep, WorkflowStage, WorkflowState,
} from "@/core/bindings";
import { randomUuid } from "@/core/randomId";
import { logWarn } from "@/core/log";
import { useRunStore } from "@/core/runStore";
import { createSnapshotReader } from "@/core/snapshotReader";
import { ipc } from "@/core/transport";

export const WORKFLOW_PROGRESS_STAGES: readonly WorkflowStage[] = [
  "plan", "awaiting_approval", "execute", "verify", "completed",
];

const ACTIVE_BACKGROUND_JOB_STATUSES: ReadonlySet<BackgroundTaskStatus> = new Set([
  "queued", "running", "awaiting_approval",
]);

export const isBackgroundJobActive = (status: BackgroundTaskStatus): boolean =>
  ACTIVE_BACKGROUND_JOB_STATUSES.has(status);

function compareJobs(a: BackgroundTaskInfo, b: BackgroundTaskInfo): number {
  const aActive = isBackgroundJobActive(a.status) ? 0 : 1;
  const bActive = isBackgroundJobActive(b.status) ? 0 : 1;
  return aActive !== bActive ? aActive - bActive : b.updatedAt.localeCompare(a.updatedAt);
}

export const upsertBackgroundJob = (
  backgroundJobs: readonly BackgroundTaskInfo[], incoming: BackgroundTaskInfo, maxItems = 80,
): BackgroundTaskInfo[] =>
  [incoming, ...backgroundJobs.filter((j) => j.taskId !== incoming.taskId)].sort(compareJobs).slice(0, maxItems);

export function partitionBackgroundJobs(backgroundJobs: readonly BackgroundTaskInfo[]): {
  active: BackgroundTaskInfo[];
  recent: BackgroundTaskInfo[];
} {
  const active: BackgroundTaskInfo[] = [], recent: BackgroundTaskInfo[] = [];
  for (const job of backgroundJobs) (isBackgroundJobActive(job.status) ? active : recent).push(job);
  return { active, recent };
}

export function formatBackgroundJobDuration(
  startedAt: string, updatedAt: string, nowMs?: number, active = false,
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
    id: `step-${randomUuid().slice(0, 8)}`, title: trimmed, done: false, verifyCmd: cmd,
    detail: "", files: [], commands: cmd ? [cmd] : [], risk: "low", evidence: null,
  };
}

export function createEmptyWorkflowState(conversationId: string): WorkflowState {
  return {
    conversationId, stage: "plan", summary: "", steps: [], verification: [],
    openQuestions: [], groundingWarnings: [], readFiles: [], verifiedCommands: [],
    updatedAt: "",
  };
}

export const getWorkflowStageIndex = (stage: WorkflowStage): number =>
  WORKFLOW_PROGRESS_STAGES.indexOf(stage === "dispatched" ? "execute" : stage);

export function buildWorkflowPlanPayload(
  activeWorkflow: WorkflowState | null, conversationId: string, summaryDraft: string, stepsDraft: readonly WorkflowPlanStep[],
): WorkflowState {
  const base = activeWorkflow ?? createEmptyWorkflowState(conversationId);
  return {
    ...base, conversationId,
    stage: base.stage === "completed" || base.stage === "cancelled" ? "plan" : base.stage,
    summary: summaryDraft.trim(), steps: [...stepsDraft],
  };
}

export function isWorkflowDraftDirty(
  activeWorkflow: WorkflowState | null, summaryDraft: string, stepsDraft: readonly WorkflowPlanStep[],
): boolean {
  const trimmedSummary = summaryDraft.trim();
  if (!activeWorkflow) return trimmedSummary.length > 0 || stepsDraft.length > 0;
  if (activeWorkflow.summary.trim() !== trimmedSummary || activeWorkflow.steps.length !== stepsDraft.length) return true;
  return activeWorkflow.steps.some((existing, idx) => {
    const next = stepsDraft[idx];
    return !next || existing.id !== next.id || existing.title !== next.title
      || existing.done !== next.done || (existing.verifyCmd ?? null) !== (next.verifyCmd ?? null)
      || existing.detail !== next.detail || existing.risk !== next.risk
      || (existing.evidence ?? null) !== (next.evidence ?? null)
      || existing.files.length !== next.files.length || existing.files.some((file, i) => file !== next.files[i])
      || existing.commands.length !== next.commands.length || existing.commands.some((command, i) => command !== next.commands[i]);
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

interface PendingMutation {
  result: Promise<WorkflowState | null>;
  failure: () => unknown;
}

export const useWorkflowStore = create<WorkflowStoreState>((set, get) => {
  const operationGenerations = new Map<string, number>();
  const failures = new Map<string, unknown>();
  let workflowReads = 0;
  let backgroundReads = 0;
  let mutations = 0;
  const pendingMutations = new Map<string, Set<PendingMutation>>();
  const showFailures = () => {
    let error: unknown = null;
    for (const failure of failures.values()) error = failure;
    set({ error });
  };
  const clearFailure = (scope: string) => {
    if (failures.delete(scope)) showFailures();
  };
  const beginOperation = (scope: string) => {
    const generation = (operationGenerations.get(scope) ?? 0) + 1;
    operationGenerations.set(scope, generation);
    clearFailure(scope);
    return generation;
  };
  const reportFailure = (scope: string, event: string, err: unknown, current: boolean) => {
    logWarn("workflows", event, err);
    if (current) {
      failures.delete(scope);
      failures.set(scope, err);
      showFailures();
    }
  };
  const backgroundReader = createSnapshotReader(
    async () => [...await ipc.listBackgroundTasks()].sort(compareJobs),
    (backgroundJobs) => { set({ backgroundJobs }); clearFailure("background"); },
    (err, current) => reportFailure("background", "list_background_tasks_failed", err, current),
  );
  const createWorkflowReader = (conversationId: string) => {
    const scope = `workflow:${conversationId}:read`;
    return createSnapshotReader(
      () => ipc.getWorkflowState(conversationId),
      (workflow) => {
        set((s) => ({ workflowByConversation: { ...s.workflowByConversation, [conversationId]: workflow } }));
        clearFailure(scope);
      },
      (err, current) => reportFailure(scope, "get_workflow_state_failed", err, current),
    );
  };
  const workflowReaders = new Map<string, ReturnType<typeof createWorkflowReader>>();
  const readerFor = (conversationId: string) => {
    let reader = workflowReaders.get(conversationId);
    if (!reader) {
      reader = createWorkflowReader(conversationId);
      workflowReaders.set(conversationId, reader);
    }
    return reader;
  };
  const readWorkflow = async (conversationId: string) => {
    workflowReads += 1;
    set({ loadingWorkflow: true });
    try {
      return await readerFor(conversationId).load();
    } finally {
      workflowReads -= 1;
      set({ loadingWorkflow: workflowReads > 0 });
    }
  };
  const runMutation = (conversationId: string, op: () => Promise<unknown>): Promise<WorkflowState | null> => {
    const scope = `workflow:${conversationId}`;
    const generation = beginOperation(scope);
    const reader = readerFor(conversationId);
    reader.invalidate();
    mutations += 1;
    set({ mutating: true });
    let failure: unknown = null;
    const execute = async () => {
      try {
        await op();
        // The write response may predate another accepted change. Read the current plan once it settles.
        reader.invalidate();
        const current = await readWorkflow(conversationId);
        if (!current) failure = failures.get(`${scope}:read`);
        return current;
      } catch (err) {
        failure = err;
        reader.invalidate();
        await readWorkflow(conversationId);
        reportFailure(scope, "workflow_mutation_failed", err, generation === operationGenerations.get(scope));
        return null;
      } finally {
        mutations -= 1;
        set({ mutating: mutations > 0 });
      }
    };
    const pending: PendingMutation = { result: execute(), failure: () => failure };
    const active = pendingMutations.get(conversationId) ?? new Set<PendingMutation>();
    pendingMutations.set(conversationId, active);
    active.add(pending);
    const remove = () => {
      active.delete(pending);
      if (active.size === 0) pendingMutations.delete(conversationId);
    };
    void pending.result.then(remove, remove);
    return pending.result;
  };

  return {
    backgroundJobs: [], workflowByConversation: {},
    loadingBackgroundJobs: false, loadingWorkflow: false, mutating: false,
    cancellingBackgroundJobId: null, error: null,
    clearError: () => { failures.clear(); showFailures(); },

    async refreshBackgroundJobs() {
      backgroundReads += 1;
      set({ loadingBackgroundJobs: true });
      try {
        return await backgroundReader.load() ?? get().backgroundJobs;
      } finally {
        backgroundReads -= 1;
        set({ loadingBackgroundJobs: backgroundReads > 0 });
      }
    },

    async cancelBackgroundJob(jobId) {
      if (!jobId) return false;
      const scope = `cancel:${jobId}`;
      const generation = beginOperation(scope);
      set({ cancellingBackgroundJobId: jobId });
      try {
        return await ipc.cancelBackgroundTask(jobId);
      } catch (err) {
        reportFailure(scope, "cancel_background_task_failed", err, generation === operationGenerations.get(scope));
        return false;
      } finally {
        if (generation === operationGenerations.get(scope)) {
          set((s) => ({ cancellingBackgroundJobId: s.cancellingBackgroundJobId === jobId ? null : s.cancellingBackgroundJobId }));
        }
      }
    },

    async refreshWorkflow(conversationId) {
      if (!conversationId) return null;
      beginOperation(`workflow:${conversationId}`);
      return readWorkflow(conversationId);
    },

    saveWorkflowPlan: (nextState) => runMutation(nextState.conversationId, () => ipc.saveWorkflowPlan(nextState)),
    approveWorkflowPlan: (plan) => runMutation(plan.conversationId, () => ipc.approveWorkflowPlan(plan.conversationId, plan.updatedAt)),
    advanceWorkflowStage: (conversationId, stage) =>
      conversationId ? runMutation(conversationId, () => ipc.advanceWorkflowStage(conversationId, stage)) : Promise.resolve(null),

    async runApprovedWorkflow(plan) {
      const { conversationId, updatedAt } = plan;
      // A command can arrive after approval commits but before its response and readback settle.
      // Wait and refresh state while preserving the requested revision for the backend's check.
      while (pendingMutations.has(conversationId)) {
        const pending = [...(pendingMutations.get(conversationId) ?? [])];
        const results = await Promise.all(pending.map((mutation) => mutation.result));
        const failed = results.findIndex((result) => result === null);
        if (failed !== -1) {
          reportFailure(`workflow:${conversationId}`, "workflow_run_wait_failed", pending[failed].failure(), true);
          return null;
        }
        const latest = await readWorkflow(conversationId);
        if (!latest) return null;
      }
      return runMutation(conversationId, async () => {
        const run = await ipc.runApprovedWorkflow(conversationId, updatedAt);
        useRunStore.getState().onSendResponse({ runId: run.runId, conversationId, assistantMessageId: run.assistantMessageId });
      });
    },

    async subscribeBackgroundJobs() {
      const scope = "subscription";
      const generation = beginOperation(scope);
      try {
        return await ipc.listen("background:task_updated", (job) => {
          backgroundReader.invalidate();
          if (job.conversationId) workflowReaders.get(job.conversationId)?.invalidate();
          set((s) => ({ backgroundJobs: upsertBackgroundJob(s.backgroundJobs, job) }));
        });
      } catch (err) {
        reportFailure(scope, "subscribe_background_tasks_failed", err, generation === operationGenerations.get(scope));
        return () => {};
      }
    },
  };
});

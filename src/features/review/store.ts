/**
 * 职责：统一审查与检查点状态 store，单一拥有三档审查范围（`working_tree` / `this_turn` / `conversation`）、原始与结构化 Diff、检查点增删回滚及草稿批注。
 * 边界与依赖：位于 `src/features/review/`，仅依赖 `@/core/bindings`、`@/core/transport` 与本模块类型，严禁跨 feature 引用。
 * 核心不变量/约束：单调递增 `refreshSeq` 配合 `owner` 防止切换对话或范围时过期异步结果回写；非 Git 目录在 `working_tree` 范围绝不误调 `getGitDiff`；按 `(conversationId, workspaceCwd)` 隔离批注草稿。
 */
import { create } from "zustand";
import type { DiffHunk, HunkDecision, GitCheckpoint, StructuredDiff, WorkspaceHookSummary } from "@/core/bindings";
import { ipc } from "@/core/transport";
import type { ReviewAnnotation, ReviewDiffScope } from "@/features/review/types";

export interface ReviewFeedback {
  owner: string;
  notice: string | null;
  /** The raw failure, rendered through `describeAppError` so coded errors show localized copy. */
  error: unknown;
}

interface ReviewState {
  /** The task whose workspace produced `diff`, `workingTreeDiffText`, `checkpoints` and `error`. */
  owner: string | null;
  scope: ReviewDiffScope;
  selectedCheckpointId: string | null;
  diff: StructuredDiff | null;
  /** Raw unified diff from `get_git_diff` when `scope === "working_tree"`. */
  workingTreeDiffText: string;
  branch: string | null;
  worktreePath: string | null;
  checkpoints: GitCheckpoint[];
  hooks: WorkspaceHookSummary[];
  /**
   * Draft line annotations, kept per conversation and bound folder (`reviewAnnotationKey`) so a
   * conversation switch neither loses them nor shows them in another conversation. Like file
   * editor drafts they live in memory only and do not survive a reload.
   */
  annotationsByKey: Record<string, ReviewAnnotation[]>;
  loading: boolean;
  mutating: boolean;
  /** The raw failure, rendered through `describeAppError` so coded errors show localized copy. */
  error: unknown;
  /** The last mutation result of each task, kept with the task it changed until it is seen there. */
  feedback: Record<string, ReviewFeedback>;

  approveHooks: (conversationId: string, configSha256: string) => Promise<boolean>;
  reviewHunk: (conversationId: string, filePath: string, hunk: DiffHunk, decision: HunkDecision) => Promise<boolean>;
  setScope: (scope: ReviewDiffScope) => void;
  setSelectedCheckpointId: (checkpointId: string | null) => void;
  /** Drops this mutation result if it is still its task's kept one; called once the user has seen it. */
  clearFeedback: (seen: ReviewFeedback) => void;
  refresh: (
    conversationId: string,
    overrideScope?: ReviewDiffScope,
    overrideCheckpointId?: string | null,
  ) => Promise<void>;
  addAnnotation: (key: string, annotation: Omit<ReviewAnnotation, "id">) => void;
  removeAnnotation: (key: string, id: string) => void;
  clearAnnotations: (key: string) => void;
  createCheckpoint: (
    conversationId: string,
    label: string,
  ) => Promise<GitCheckpoint | null>;
  revertFile: (
    conversationId: string,
    checkpointId: string,
    filePath: string,
  ) => Promise<boolean>;
  rollbackToCheckpoint: (
    conversationId: string,
    checkpointId: string,
    truncateConversation: boolean,
  ) => Promise<boolean>;
}

let annotationSeq = 0;

/** The draft-annotation slot for one conversation in one bound folder. */
export function reviewAnnotationKey(conversationId: string, workspaceCwd: string): string {
  return `${conversationId}\u0000${workspaceCwd}`;
}

function withoutOwner(feedback: Record<string, ReviewFeedback>, owner: string): Record<string, ReviewFeedback> {
  const { [owner]: _dropped, ...rest } = feedback;
  return rest;
}

export const useReviewStore = create<ReviewState>((set, get) => {
  let refreshSeq = 0;

  /**
   * Runs a revert or rollback for `owner`. Its result is recorded for that task only, and the diff is
   * re-read only while that task is still the one shown; otherwise its next view reads it.
   */
  async function mutate(owner: string, run: () => Promise<string | null>): Promise<boolean> {
    set((state) => ({ mutating: true, feedback: withoutOwner(state.feedback, owner) }));
    const record = (notice: string | null, error: unknown) =>
      set((state) => ({ mutating: false, feedback: { ...state.feedback, [owner]: { owner, notice, error } } }));
    try {
      record(await run(), null);
      if (get().owner === owner) await get().refresh(owner);
      return true;
    } catch (err) {
      record(null, err);
      return false;
    }
  }

  return {
    owner: null,
    scope: "working_tree",
    selectedCheckpointId: null,
    diff: null,
    workingTreeDiffText: "",
    branch: null,
    worktreePath: null,
    checkpoints: [], hooks: [],
    annotationsByKey: {},
    loading: false,
    mutating: false,
    error: null,
    feedback: {},

    setScope: (scope) => set({ scope }),
    setSelectedCheckpointId: (selectedCheckpointId) => set({ selectedCheckpointId }),
    clearFeedback: (seen) =>
      set((state) => (state.feedback[seen.owner] === seen ? { feedback: withoutOwner(state.feedback, seen.owner) } : {})),

    async refresh(conversationId, overrideScope, overrideCheckpointId) {
      refreshSeq += 1;
      const seq = refreshSeq;
      if (!conversationId.trim()) {
        set({
          owner: null,
          diff: null,
          workingTreeDiffText: "",
          branch: null,
          worktreePath: null,
          checkpoints: [], hooks: [],
          selectedCheckpointId: null,
          error: null,
          loading: false,
        });
        return;
      }
      const scope = overrideScope ?? get().scope;
      const checkpointId =
        overrideCheckpointId !== undefined
          ? overrideCheckpointId
          : get().selectedCheckpointId;
      // A read for another task drops the previous task's results instead of showing them meanwhile.
      set((state) =>
        state.owner === conversationId
          ? { loading: true, error: null }
          : {
              owner: conversationId,
              loading: true,
              error: null,
              diff: null,
              workingTreeDiffText: "",
              branch: null,
              worktreePath: null,
              checkpoints: [], hooks: [],
            },
      );

      try {
        const hooks = await ipc.listWorkspaceHooks(conversationId);
        if (get().owner !== conversationId || seq !== refreshSeq) return;
        if (scope === "working_tree") {
          const status = await ipc.getWorkspaceStatus(conversationId);
          if (get().owner !== conversationId || seq !== refreshSeq) return;
          const checkpoints = status.checkpoints ?? [];
          const activeStillExists = checkpointId
            ? checkpoints.some((c) => c.id === checkpointId)
            : false;

          if (!status.isGitRepo) {
            set({
              diff: { scope: "working_tree", isGitRepo: false, files: [], notice: null },
              workingTreeDiffText: "",
              branch: null,
              worktreePath: null,
              checkpoints: [], hooks: [],
              selectedCheckpointId: null,
              loading: false,
            });
            return;
          }

          const rawDiff = await ipc.getGitDiff(conversationId);
          if (get().owner !== conversationId || seq !== refreshSeq) return;
          set({
            diff: { scope: "working_tree", isGitRepo: true, files: [], notice: null },
            workingTreeDiffText: rawDiff,
            branch: status.branch ?? null,
            worktreePath: status.worktreePath ?? null,
            checkpoints, hooks,
            selectedCheckpointId: activeStillExists ? checkpointId : null,
            loading: false,
          });
          return;
        }

        const [status, diff] = await Promise.all([
          ipc.getWorkspaceStatus(conversationId),
          ipc.getStructuredDiff(
            conversationId,
            scope,
            scope === "this_turn" ? checkpointId : null,
          ),
        ]);
        const checkpoints = status.checkpoints ?? [];
        const activeStillExists = checkpointId
          ? checkpoints.some((c) => c.id === checkpointId)
          : false;
        if (get().owner !== conversationId || seq !== refreshSeq) return;
        set({
          diff,
          workingTreeDiffText: "",
          branch: status.branch ?? null,
          worktreePath: status.worktreePath ?? null,
          checkpoints, hooks,
          selectedCheckpointId: activeStillExists ? checkpointId : null,
          loading: false,
        });
      } catch (err) {
        if (get().owner !== conversationId || seq !== refreshSeq) return;
        set({
          loading: false,
          error: err,
        });
      }
    },

    addAnnotation: (key, annotation) => {
      annotationSeq += 1;
      const id = `ann-${Date.now()}-${annotationSeq}`;
      set((state) => ({
        annotationsByKey: {
          ...state.annotationsByKey,
          [key]: [...(state.annotationsByKey[key] ?? []), { ...annotation, id }],
        },
      }));
    },

    removeAnnotation: (key, id) => {
      set((state) => ({
        annotationsByKey: {
          ...state.annotationsByKey,
          [key]: (state.annotationsByKey[key] ?? []).filter((a) => a.id !== id),
        },
      }));
    },

    clearAnnotations: (key) => {
      set((state) => {
        const { [key]: _cleared, ...rest } = state.annotationsByKey;
        return { annotationsByKey: rest };
      });
    },

    async createCheckpoint(conversationId, label) {
      const trimmed = label.trim();
      if (!conversationId.trim() || !trimmed) return null;
      set((state) => ({ mutating: true, feedback: withoutOwner(state.feedback, conversationId) }));
      try {
        const created = await ipc.createCheckpoint(conversationId, trimmed);
        set({ mutating: false });
        if (get().owner === conversationId) await get().refresh(conversationId);
        return created;
      } catch (err) {
        set((state) => ({
          mutating: false,
          feedback: { ...state.feedback, [conversationId]: { owner: conversationId, notice: null, error: err } },
        }));
        return null;
      }
    },

    approveHooks: (conversationId, configSha256) =>
      !conversationId.trim() || !configSha256.trim()
        ? Promise.resolve(false)
        : mutate(conversationId, async () => { await ipc.approveWorkspaceHooks(conversationId, configSha256.trim()); return null; }),

    reviewHunk: (conversationId, filePath, hunk, decision) => mutate(conversationId, () => ipc.reviewHunk({
      conversationId, filePath, hunk, decision, scope: get().scope,
      checkpointId: get().scope === "this_turn" ? get().selectedCheckpointId : null,
    })),

    async revertFile(conversationId, checkpointId, filePath) {
      if (!conversationId.trim() || !checkpointId.trim() || !filePath.trim()) {
        return false;
      }
      return mutate(conversationId, () => ipc.revertCheckpointFile(conversationId, checkpointId, filePath));
    },

    async rollbackToCheckpoint(conversationId, checkpointId, truncateConversation) {
      if (!conversationId.trim() || !checkpointId.trim()) {
        return false;
      }
      return mutate(conversationId, () => ipc.rollbackCheckpoint(conversationId, checkpointId, truncateConversation));
    },
  };
});

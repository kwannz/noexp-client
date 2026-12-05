/**
 * 职责：统一变更审阅面板（`ReviewPane`）的状态源，管理结构化 Diff、Git 对象锚点、检查点创建/回退、工作区钩子审批与会话级批注草稿。
 * 边界与依赖：依赖 `zustand`、`@/core/{bindings,gitDiff,transport}` 与 `./types`，零跨 `features/` 依赖。
 * 核心不变量/约束：读取结果严格归属发起会话 `owner`（跨会话切换绝不串读错误或变更）；批注按 `conversationId\0workspaceCwd` 隔离保留。
 */
import { create } from "zustand";
import type { DiffHunk, HunkDecision, GitCheckpoint, StructuredDiff, WorkspaceHookSummary } from "@/core/bindings";
import { parseWorkspaceDiff } from "@/core/gitDiff";
import { ipc } from "@/core/transport";
import type { ReviewAnnotation, ReviewDiffScope } from "@/features/review/types";

export interface ReviewFeedback {
  owner: string;
  notice: string | null;
  error: unknown;
}

interface ReviewState {
  owner: string | null;
  scope: ReviewDiffScope;
  selectedCheckpointId: string | null;
  diff: StructuredDiff | null;
  checkpoints: GitCheckpoint[];
  hooks: WorkspaceHookSummary[];
  revisionsByPath: Record<string, { before: string | null; after: string | null }>;
  annotationsByKey: Record<string, ReviewAnnotation[]>;
  loading: boolean;
  mutating: boolean;
  error: unknown;
  feedback: Record<string, ReviewFeedback>;
  setScope: (scope: ReviewDiffScope) => void;
  setSelectedCheckpointId: (checkpointId: string | null) => void;
  clearFeedback: (seen: ReviewFeedback) => void;
  refresh: (conversationId: string, overrideScope?: ReviewDiffScope, overrideCheckpointId?: string | null) => Promise<void>;
  addAnnotation: (key: string, annotation: Omit<ReviewAnnotation, "id">) => void;
  removeAnnotation: (key: string, id: string) => void;
  clearAnnotations: (key: string) => void;
  reviewHunk: (conversationId: string, filePath: string, hunk: DiffHunk, decision: HunkDecision) => Promise<boolean>;
  revertFile: (conversationId: string, checkpointId: string, filePath: string) => Promise<boolean>;
  rollbackToCheckpoint: (conversationId: string, checkpointId: string, truncateConversation: boolean) => Promise<boolean>;
  createCheckpoint: (conversationId: string, label: string) => Promise<GitCheckpoint | null>;
  approveHooks: (conversationId: string, configSha256: string) => Promise<boolean>;
}

let annotationSeq = 0;

export const reviewAnnotationKey = (conversationId: string, workspaceCwd: string): string => `${conversationId}\u0000${workspaceCwd}`;

function withoutOwner(feedback: Record<string, ReviewFeedback>, owner: string): Record<string, ReviewFeedback> {
  const { [owner]: _dropped, ...rest } = feedback;
  return rest;
}

export const useReviewStore = create<ReviewState>((set, get) => {
  async function mutate(owner: string, run: () => Promise<string | null>): Promise<boolean> {
    set((s) => ({ mutating: true, feedback: withoutOwner(s.feedback, owner) }));
    const record = (notice: string | null, error: unknown) =>
      set((s) => ({ mutating: false, feedback: { ...s.feedback, [owner]: { owner, notice, error } } }));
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
    owner: null, scope: "this_turn", selectedCheckpointId: null, diff: null,
    checkpoints: [], hooks: [], revisionsByPath: {}, annotationsByKey: {},
    loading: false, mutating: false, error: null, feedback: {},

    setScope: (scope) => set({ scope }),
    setSelectedCheckpointId: (selectedCheckpointId) => set({ selectedCheckpointId }),
    clearFeedback: (seen) => set((s) => (s.feedback[seen.owner] === seen ? { feedback: withoutOwner(s.feedback, seen.owner) } : {})),

    async refresh(conversationId, overrideScope, overrideCheckpointId) {
      if (!conversationId.trim()) {
        set({ owner: null, diff: null, checkpoints: [], hooks: [], revisionsByPath: {}, selectedCheckpointId: null, error: null, loading: false });
        return;
      }
      const scope = overrideScope ?? get().scope;
      const checkpointId = overrideCheckpointId !== undefined ? overrideCheckpointId : get().selectedCheckpointId;
      set((s) => s.owner === conversationId
        ? { loading: true, error: null }
        : { owner: conversationId, loading: true, error: null, diff: null, checkpoints: [], hooks: [], revisionsByPath: {} });
      try {
        const [status, diff, hooks] = await Promise.all([
          ipc.getWorkspaceStatus(conversationId),
          ipc.getStructuredDiff(conversationId, scope, scope === "this_turn" ? checkpointId : null),
          ipc.listWorkspaceHooks(conversationId),
        ]);
        const rawPatch = diff.isGitRepo ? await ipc.getGitDiff(conversationId) : "";
        const checkpoints = status.checkpoints ?? [];
        const activeStillExists = checkpointId ? checkpoints.some((c) => c.id === checkpointId) : false;
        const { revisionsByPath } = parseWorkspaceDiff(rawPatch);
        if (get().owner !== conversationId) return;
        set({ diff, checkpoints, hooks, revisionsByPath, selectedCheckpointId: activeStillExists ? checkpointId : null, loading: false });
      } catch (err) {
        if (get().owner === conversationId) set({ loading: false, error: err });
      }
    },

    addAnnotation: (key, annotation) => {
      const id = `ann-${Date.now()}-${++annotationSeq}`;
      set((s) => ({ annotationsByKey: { ...s.annotationsByKey, [key]: [...(s.annotationsByKey[key] ?? []), { ...annotation, id }] } }));
    },
    removeAnnotation: (key, id) =>
      set((s) => ({ annotationsByKey: { ...s.annotationsByKey, [key]: (s.annotationsByKey[key] ?? []).filter((a) => a.id !== id) } })),
    clearAnnotations: (key) =>
      set((s) => { const { [key]: _cleared, ...rest } = s.annotationsByKey; return { annotationsByKey: rest }; }),

    reviewHunk: (conversationId, filePath, hunk, decision) => mutate(conversationId, () => ipc.reviewHunk({
      conversationId, filePath, hunk, decision, scope: get().scope,
      checkpointId: get().scope === "this_turn" ? get().selectedCheckpointId : null,
    })),

    revertFile: (conversationId, checkpointId, filePath) =>
      !conversationId.trim() || !checkpointId.trim() || !filePath.trim()
        ? Promise.resolve(false) : mutate(conversationId, () => ipc.revertCheckpointFile(conversationId, checkpointId, filePath)),

    rollbackToCheckpoint: (conversationId, checkpointId, truncateConversation) =>
      !conversationId.trim() || !checkpointId.trim()
        ? Promise.resolve(false) : mutate(conversationId, () => ipc.rollbackCheckpoint(conversationId, checkpointId, truncateConversation)),

    async createCheckpoint(conversationId, label) {
      const trimmed = label.trim();
      if (!conversationId.trim() || !trimmed) return null;
      let created: GitCheckpoint | null = null;
      await mutate(conversationId, async () => { created = await ipc.createCheckpoint(conversationId, trimmed); return null; });
      return created;
    },

    approveHooks: (conversationId, configSha256) =>
      !conversationId.trim() || !configSha256.trim()
        ? Promise.resolve(false)
        : mutate(conversationId, async () => { await ipc.approveWorkspaceHooks(conversationId, configSha256.trim()); return null; }),
  };
});

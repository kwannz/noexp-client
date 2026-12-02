import { create } from "zustand";
import type { GitCheckpoint, StructuredDiff } from "@/core/bindings";
import { ipc } from "@/core/transport";
import type { ReviewAnnotation, ReviewDiffScope } from "@/features/review/types";

export interface ReviewFeedback {
  owner: string;
  notice: string | null;
  /** The raw failure, rendered through `describeAppError` so coded errors show localized copy. */
  error: unknown;
}

interface ReviewState {
  /** The task whose workspace produced `diff`, `checkpoints` and `error`. */
  owner: string | null;
  scope: ReviewDiffScope;
  selectedCheckpointId: string | null;
  diff: StructuredDiff | null;
  checkpoints: GitCheckpoint[];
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
  /** The last revert or rollback result of each task, kept with the task it changed until it is seen there. */
  feedback: Record<string, ReviewFeedback>;

  setScope: (scope: ReviewDiffScope) => void;
  setSelectedCheckpointId: (checkpointId: string | null) => void;
  /** Drops this revert or rollback result if it is still its task's kept one; called once the user has seen it. */
  clearFeedback: (seen: ReviewFeedback) => void;
  refresh: (
    conversationId: string,
    overrideScope?: ReviewDiffScope,
    overrideCheckpointId?: string | null,
  ) => Promise<void>;
  addAnnotation: (key: string, annotation: Omit<ReviewAnnotation, "id">) => void;
  removeAnnotation: (key: string, id: string) => void;
  clearAnnotations: (key: string) => void;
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
  /**
   * Runs a revert or rollback for `owner`. Its result is recorded for that task only, and the diff is
   * re-read only while that task is still the one shown; otherwise its next view reads it.
   */
  async function mutate(owner: string, run: () => Promise<string>): Promise<boolean> {
    // Starting replaces only this task's earlier result; other tasks keep theirs until they are seen.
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
    scope: "this_turn",
    selectedCheckpointId: null,
    diff: null,
    checkpoints: [],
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
      if (!conversationId.trim()) {
        set({
          owner: null,
          diff: null,
          checkpoints: [],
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
      set((state) => state.owner === conversationId
        ? { loading: true, error: null }
        : { owner: conversationId, loading: true, error: null, diff: null, checkpoints: [] });
      try {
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
        if (get().owner !== conversationId) return;
        set({
          diff,
          checkpoints,
          selectedCheckpointId: activeStillExists ? checkpointId : null,
          loading: false,
        });
      } catch (err) {
        if (get().owner !== conversationId) return;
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

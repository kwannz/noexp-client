import { create } from "zustand";
import type { GitCheckpoint, StructuredDiff } from "@/core/bindings";
import { ipc } from "@/core/transport";
import { extractErrorMessage } from "@/ui/utils";
import type { ReviewAnnotation, ReviewDiffScope } from "@/features/review/types";

export interface ReviewFeedback {
  owner: string;
  notice: string | null;
  error: string | null;
}

interface ReviewState {
  /** The task whose workspace produced `diff`, `checkpoints` and `error`. */
  owner: string | null;
  scope: ReviewDiffScope;
  selectedCheckpointId: string | null;
  diff: StructuredDiff | null;
  checkpoints: GitCheckpoint[];
  annotations: ReviewAnnotation[];
  loading: boolean;
  mutating: boolean;
  error: string | null;
  /** The last revert or rollback result, kept with the task it changed even after a switch. */
  feedback: ReviewFeedback | null;

  setScope: (scope: ReviewDiffScope) => void;
  setSelectedCheckpointId: (checkpointId: string | null) => void;
  /** Drops this revert or rollback result if it is still the kept one; called once the user has seen it. */
  clearFeedback: (seen: ReviewFeedback) => void;
  refresh: (
    conversationId: string,
    overrideScope?: ReviewDiffScope,
    overrideCheckpointId?: string | null,
  ) => Promise<void>;
  addAnnotation: (annotation: Omit<ReviewAnnotation, "id">) => void;
  removeAnnotation: (id: string) => void;
  clearAnnotations: () => void;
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

export const useReviewStore = create<ReviewState>((set, get) => {
  /**
   * Runs a revert or rollback for `owner`. Its result is recorded for that task only, and the diff is
   * re-read only while that task is still the one shown; otherwise its next view reads it.
   */
  async function mutate(owner: string, run: () => Promise<string>): Promise<boolean> {
    set({ mutating: true, feedback: null });
    try {
      const notice = await run();
      set({ mutating: false, feedback: { owner, notice, error: null } });
      if (get().owner === owner) await get().refresh(owner);
      return true;
    } catch (err) {
      set({ mutating: false, feedback: { owner, notice: null, error: extractErrorMessage(err) } });
      return false;
    }
  }

  return {
    owner: null,
    scope: "this_turn",
    selectedCheckpointId: null,
    diff: null,
    checkpoints: [],
    annotations: [],
    loading: false,
    mutating: false,
    error: null,
    feedback: null,

    setScope: (scope) => set({ scope }),
    setSelectedCheckpointId: (selectedCheckpointId) => set({ selectedCheckpointId }),
    clearFeedback: (seen) => set((state) => (state.feedback === seen ? { feedback: null } : {})),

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
          error: extractErrorMessage(err),
        });
      }
    },

    addAnnotation: (annotation) => {
      annotationSeq += 1;
      const id = `ann-${Date.now()}-${annotationSeq}`;
      set((state) => ({
        annotations: [...state.annotations, { ...annotation, id }],
      }));
    },

    removeAnnotation: (id) => {
      set((state) => ({
        annotations: state.annotations.filter((a) => a.id !== id),
      }));
    },

    clearAnnotations: () => set({ annotations: [] }),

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

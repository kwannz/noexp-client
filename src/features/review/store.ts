import { create } from "zustand";
import type { GitCheckpoint, StructuredDiff } from "@/core/bindings";
import { ipc } from "@/core/transport";
import { extractErrorMessage } from "@/ui/utils";
import type { ReviewAnnotation, ReviewDiffScope } from "@/features/review/types";

interface ReviewState {
  /** The task whose workspace produced `diff`, `checkpoints`, `error` and `notice`. */
  owner: string | null;
  scope: ReviewDiffScope;
  selectedCheckpointId: string | null;
  diff: StructuredDiff | null;
  checkpoints: GitCheckpoint[];
  annotations: ReviewAnnotation[];
  loading: boolean;
  mutating: boolean;
  error: string | null;
  notice: string | null;

  setScope: (scope: ReviewDiffScope) => void;
  setSelectedCheckpointId: (checkpointId: string | null) => void;
  clearFeedback: () => void;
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

export const useReviewStore = create<ReviewState>((set, get) => ({
  owner: null,
  scope: "this_turn",
  selectedCheckpointId: null,
  diff: null,
  checkpoints: [],
  annotations: [],
  loading: false,
  mutating: false,
  error: null,
  notice: null,

  setScope: (scope) => set({ scope }),
  setSelectedCheckpointId: (selectedCheckpointId) => set({ selectedCheckpointId }),
  clearFeedback: () => set({ error: null, notice: null }),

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
      : { owner: conversationId, loading: true, error: null, notice: null, diff: null, checkpoints: [] });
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
    set({ owner: conversationId, mutating: true, error: null, notice: null });
    try {
      const msg = await ipc.revertCheckpointFile(
        conversationId,
        checkpointId,
        filePath,
      );
      set({ mutating: false, notice: msg });
      await get().refresh(conversationId);
      return true;
    } catch (err) {
      set({ mutating: false, error: extractErrorMessage(err) });
      return false;
    }
  },

  async rollbackToCheckpoint(conversationId, checkpointId, truncateConversation) {
    if (!conversationId.trim() || !checkpointId.trim()) {
      return false;
    }
    set({ owner: conversationId, mutating: true, error: null, notice: null });
    try {
      const msg = await ipc.rollbackCheckpoint(
        conversationId,
        checkpointId,
        truncateConversation,
      );
      set({ mutating: false, notice: msg });
      await get().refresh(conversationId);
      return true;
    } catch (err) {
      set({ mutating: false, error: extractErrorMessage(err) });
      return false;
    }
  },
}));

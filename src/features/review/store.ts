import { create } from "zustand";
import type { GitCheckpoint, StructuredDiff } from "@/core/bindings";
import { ipc } from "@/core/transport";
import type { ReviewAnnotation, ReviewDiffScope } from "@/features/review/types";

interface ReviewState {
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
  notice: string | null;

  setScope: (scope: ReviewDiffScope) => void;
  setSelectedCheckpointId: (checkpointId: string | null) => void;
  clearFeedback: () => void;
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
  /** Initializes Git in a plain bound folder (no commit) so review and checkpoints become available. */
  initGit: (conversationId: string) => Promise<boolean>;
}

let annotationSeq = 0;

/** The draft-annotation slot for one conversation in one bound folder. */
export function reviewAnnotationKey(conversationId: string, workspaceCwd: string): string {
  return `${conversationId}\u0000${workspaceCwd}`;
}

export const useReviewStore = create<ReviewState>((set, get) => ({
  scope: "this_turn",
  selectedCheckpointId: null,
  diff: null,
  checkpoints: [],
  annotationsByKey: {},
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
    set({ loading: true, error: null });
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
      set({
        diff,
        checkpoints,
        selectedCheckpointId: activeStillExists ? checkpointId : null,
        loading: false,
      });
    } catch (err) {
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
    set({ mutating: true, error: null, notice: null });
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
      set({ mutating: false, error: err });
      return false;
    }
  },

  async initGit(conversationId) {
    set({ mutating: true, error: null, notice: null });
    try {
      await ipc.initWorkspaceGit(conversationId);
      set({ mutating: false });
      await get().refresh(conversationId);
      return true;
    } catch (err) {
      set({ mutating: false, error: err });
      return false;
    }
  },

  async rollbackToCheckpoint(conversationId, checkpointId, truncateConversation) {
    if (!conversationId.trim() || !checkpointId.trim()) {
      return false;
    }
    set({ mutating: true, error: null, notice: null });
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
      set({ mutating: false, error: err });
      return false;
    }
  },
}));

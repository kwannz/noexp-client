/**
 * Single Source of Truth (M12 #6):
 * Sole owner of delayed conversation deletion undo staging (`pendingDelete`)
 * and optimistic conversation title hints (`titleHints`).
 */
import { create } from "zustand";
import { logWarn } from "@/core/log";

const UNDO_DELETE_DELAY_MS = 5000;

export type PostDeleteAction =
  | { type: "keep-active" }
  | { type: "select"; conversationId: string }
  | { type: "clear-active" }
  | { type: "create-new" };

/**
 * Decides what active conversation to show after deleting a conversation.
 * When a search filter is active and the last matching result is removed,
 * we never auto-create a spurious new conversation (D-06).
 */
export function resolvePostDeleteAction(params: {
  deletedId: string;
  activeConvId: string | null;
  searchQuery: string;
  remainingInCurrentView: ReadonlyArray<{ id: string }>;
  remainingUnfiltered?: ReadonlyArray<{ id: string }>;
}): PostDeleteAction {
  if (params.activeConvId !== params.deletedId) {
    return { type: "keep-active" };
  }
  if (params.remainingInCurrentView.length > 0) {
    return {
      type: "select",
      conversationId: params.remainingInCurrentView[0].id,
    };
  }
  if (params.searchQuery.trim().length > 0) {
    if (params.remainingUnfiltered && params.remainingUnfiltered.length > 0) {
      return {
        type: "select",
        conversationId: params.remainingUnfiltered[0].id,
      };
    }
    return { type: "clear-active" };
  }
  return { type: "create-new" };
}

export interface PendingDeleteInfo {
  id: string;
  title: string;
  wasActive: boolean;
}

export interface StageDeleteOptions {
  id: string;
  title: string;
  wasActive: boolean;
  delayMs?: number;
  onCommit: () => Promise<void> | void;
  onRestore: () => Promise<void> | void;
}

interface ActivePendingDelete {
  info: PendingDeleteInfo;
  timerId: ReturnType<typeof setTimeout> | null;
  onCommit: () => Promise<void> | void;
  onRestore: () => Promise<void> | void;
}

interface SidebarStoreState {
  pendingDelete: PendingDeleteInfo | null;
  titleHints: Record<string, string>;
  rememberTitle: (id: string, title: string) => void;
  stageDelete: (options: StageDeleteOptions) => void;
  undoDelete: () => Promise<boolean>;
  commitPendingDelete: () => Promise<boolean>;
}

let activePending: ActivePendingDelete | null = null;

function clearActiveTimer(): void {
  if (activePending?.timerId !== null && activePending?.timerId !== undefined) {
    clearTimeout(activePending.timerId);
    activePending.timerId = null;
  }
}

export const useSidebarStore = create<SidebarStoreState>((set, get) => ({
  pendingDelete: null,
  titleHints: {},

  rememberTitle: (id, title) => {
    set((state) => ({
      titleHints: { ...state.titleHints, [id]: title },
    }));
  },

  stageDelete: (options) => {
    // If another conversation is already waiting for delayed delete, commit it immediately.
    if (activePending && activePending.info.id !== options.id) {
      const previous = activePending;
      clearActiveTimer();
      activePending = null;
      Promise.resolve(previous.onCommit()).catch((err) => {
        logWarn("sidebar", "commit_prior_pending_delete_failed", err);
      });
    } else if (activePending && activePending.info.id === options.id) {
      clearActiveTimer();
      activePending = null;
    }

    const delayMs = options.delayMs ?? UNDO_DELETE_DELAY_MS;
    const info: PendingDeleteInfo = {
      id: options.id,
      title: options.title,
      wasActive: options.wasActive,
    };

    const timerId = setTimeout(() => {
      void get().commitPendingDelete();
    }, delayMs);

    activePending = {
      info,
      timerId,
      onCommit: options.onCommit,
      onRestore: options.onRestore,
    };

    set({ pendingDelete: info });
  },

  undoDelete: async () => {
    if (!activePending) return false;
    const current = activePending;
    clearActiveTimer();
    activePending = null;
    set({ pendingDelete: null });
    await current.onRestore();
    return true;
  },

  commitPendingDelete: async () => {
    if (!activePending) return false;
    const current = activePending;
    clearActiveTimer();
    activePending = null;
    set({ pendingDelete: null });
    await current.onCommit();
    return true;
  },
}));

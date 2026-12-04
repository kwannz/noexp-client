/**
 * 职责：唯一持有侧边栏会话延迟删除撤销暂存态（`pendingDelete`）与乐观标题提示（`titleHints`）。
 * 边界与依赖：归属 `features/sidebar`；仅依赖 `zustand` 与 `@/core/log`。
 * 核心不变量：同一时刻仅暂存单个待删会话（新暂存自动提交旧暂存）；过滤视图清空时不误建空白新对话。
 */
import { create } from "zustand";
import { logWarn } from "@/core/log";

const UNDO_DELETE_DELAY_MS = 5000;

export type PostDeleteAction =
  | { type: "keep-active" }
  | { type: "select"; conversationId: string }
  | { type: "clear-active" }
  | { type: "create-new" };

export function resolvePostDeleteAction(params: {
  deletedId: string;
  activeConvId: string | null;
  searchQuery: string;
  remainingInCurrentView: ReadonlyArray<{ id: string }>;
  remainingUnfiltered?: ReadonlyArray<{ id: string }>;
}): PostDeleteAction {
  if (params.activeConvId !== params.deletedId) return { type: "keep-active" };
  if (params.remainingInCurrentView.length > 0) return { type: "select", conversationId: params.remainingInCurrentView[0].id };
  if (params.searchQuery.trim().length > 0) {
    return params.remainingUnfiltered?.length
      ? { type: "select", conversationId: params.remainingUnfiltered[0].id }
      : { type: "clear-active" };
  }
  return { type: "create-new" };
}

export interface PendingDeleteInfo {
  id: string;
  title: string;
  wasActive: boolean;
}

export interface StageDeleteOptions extends PendingDeleteInfo {
  delayMs?: number;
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

let activePending: {
  info: PendingDeleteInfo;
  timerId: ReturnType<typeof setTimeout> | null;
  onCommit: () => Promise<void> | void;
  onRestore: () => Promise<void> | void;
} | null = null;

function clearActiveTimer(): void {
  if (activePending?.timerId != null) {
    clearTimeout(activePending.timerId);
    activePending.timerId = null;
  }
}

export const useSidebarStore = create<SidebarStoreState>((set, get) => ({
  pendingDelete: null,
  titleHints: {},
  rememberTitle: (id, title) => set((s) => ({ titleHints: { ...s.titleHints, [id]: title } })),

  stageDelete: (options) => {
    if (activePending && activePending.info.id !== options.id) {
      const prev = activePending;
      clearActiveTimer();
      activePending = null;
      Promise.resolve(prev.onCommit()).catch((err) => logWarn("sidebar", "commit_prior_pending_delete_failed", err));
    } else if (activePending?.info.id === options.id) {
      clearActiveTimer();
      activePending = null;
    }
    const info: PendingDeleteInfo = { id: options.id, title: options.title, wasActive: options.wasActive };
    const timerId = setTimeout(() => { void get().commitPendingDelete(); }, options.delayMs ?? UNDO_DELETE_DELAY_MS);
    activePending = { info, timerId, onCommit: options.onCommit, onRestore: options.onRestore };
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

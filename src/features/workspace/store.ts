/**
 * 职责：会话绑定本地工作区状态（`WorkspaceStatus`）、工作树分支创建与 Git 初始化动作的唯一状态源。
 * 边界与依赖：依赖 `zustand`、`@/core/bindings` 与 `@/core/transport`；变更审阅、检查点与钩子统一归口 `features/review`。
 * 核心不变量/约束：按会话维度的状态拉取受单调版本号防乱序保护；仅当 `rootPath` 非空时视为已绑定工作区。
 */
import { create } from "zustand";
import type { WorkspaceBinding, WorkspaceStatus } from "@/core/bindings";
import { ipc } from "@/core/transport";

export function isWorkspaceBound(status: WorkspaceStatus | null): boolean {
  return Boolean(status?.rootPath?.trim());
}

export function validateBranchName(raw: string): boolean {
  const name = raw.trim();
  if (!name || name.length > 120 || /\s/.test(name)) return false;
  if (name.startsWith("-") || name.startsWith("/") || name.endsWith("/")) return false;
  if (name.startsWith(".") || name.endsWith(".") || name.endsWith(".lock")) return false;
  return !(name.includes("..") || name.includes("//") || name.includes("@{") || /[~^:?*[\\\x00-\x1f\x7f]/.test(name));
}

export interface WorkspaceSnapshot {
  creation: { path: string; dismissed: boolean } | null;
  status: WorkspaceStatus | null;
  loadingStatus: boolean;
  mutating: boolean;
  error: unknown;
}

interface WorkspaceStoreState {
  byConversation: Record<string, WorkspaceSnapshot>;
  recordCreation: (conversationId: string, path: string) => boolean;
  dismissCreation: (conversationId: string) => void;
  refreshStatus: (conversationId: string) => Promise<WorkspaceStatus | null>;
  bindWorkspace: (conversationId: string, workspaceRoot: string | null) => Promise<WorkspaceBinding | null>;
  createWorktree: (conversationId: string, branchName: string) => Promise<boolean>;
  initGit: (conversationId: string) => Promise<boolean>;
}

const EMPTY_WORKSPACE: WorkspaceSnapshot = {
  creation: null,
  status: null,
  loadingStatus: false,
  mutating: false,
  error: null,
};

export function useWorkspaceSnapshot(conversationId: string | null): WorkspaceSnapshot {
  return useWorkspaceStore((state) => (conversationId ? state.byConversation[conversationId] ?? EMPTY_WORKSPACE : EMPTY_WORKSPACE));
}

export const useWorkspaceStore = create<WorkspaceStoreState>((set, get) => {
  const versions = new Map<string, number>();
  const update = (conversationId: string, patch: Partial<WorkspaceSnapshot>) => {
    set((state) => ({
      byConversation: {
        ...state.byConversation,
        [conversationId]: { ...(state.byConversation[conversationId] ?? EMPTY_WORKSPACE), ...patch },
      },
    }));
  };
  const nextVersion = (conversationId: string) => {
    const version = (versions.get(conversationId) ?? 0) + 1;
    versions.set(conversationId, version);
    return (patch: Partial<WorkspaceSnapshot>) => {
      if (versions.get(conversationId) === version) update(conversationId, patch);
    };
  };

  return {
    byConversation: {},

    recordCreation(conversationId, path) {
      if (get().byConversation[conversationId]?.creation?.path === path) return false;
      update(conversationId, { creation: { path, dismissed: false } });
      return true;
    },

    dismissCreation(conversationId) {
      const creation = get().byConversation[conversationId]?.creation;
      if (creation) update(conversationId, { creation: { ...creation, dismissed: true } });
    },

    async refreshStatus(conversationId) {
      if (!conversationId) return null;
      const finish = nextVersion(conversationId);
      update(conversationId, { loadingStatus: true, error: null });
      try {
        const status = await ipc.getWorkspaceStatus(conversationId);
        finish({ status, loadingStatus: false });
        return status;
      } catch (err) {
        finish({ status: null, loadingStatus: false, error: err });
        return null;
      }
    },

    async bindWorkspace(conversationId, workspaceRoot) {
      if (!conversationId) return null;
      const normalized = workspaceRoot ? workspaceRoot.trim() : null;
      update(conversationId, { mutating: true, error: null });
      let bound: WorkspaceBinding;
      try {
        bound = await ipc.bindWorkspace(conversationId, normalized || null);
      } catch (err) {
        update(conversationId, { mutating: false, error: err });
        return null;
      }
      nextVersion(conversationId);
      update(conversationId, { ...EMPTY_WORKSPACE, mutating: true });
      if (normalized) await get().refreshStatus(conversationId);
      else update(conversationId, { status: null });
      update(conversationId, { mutating: false });
      return bound;
    },

    async createWorktree(conversationId, branchName) {
      const trimmed = branchName.trim();
      if (!conversationId || !validateBranchName(trimmed)) return false;
      update(conversationId, { mutating: true, error: null });
      try {
        await ipc.createGitWorktree(conversationId, trimmed);
        nextVersion(conversationId);
        update(conversationId, { ...EMPTY_WORKSPACE, mutating: true });
        await get().refreshStatus(conversationId);
        update(conversationId, { mutating: false });
        return true;
      } catch (err) {
        update(conversationId, { mutating: false, error: err });
        return false;
      }
    },

    async initGit(conversationId) {
      if (!conversationId) return false;
      update(conversationId, { mutating: true, error: null });
      try {
        await ipc.initWorkspaceGit(conversationId);
        nextVersion(conversationId);
        await get().refreshStatus(conversationId);
        update(conversationId, { mutating: false });
        return true;
      } catch (err) {
        update(conversationId, { mutating: false, error: err });
        return false;
      }
    },
  };
});

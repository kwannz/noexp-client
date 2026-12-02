/**
 * Single Source of Truth (M12 #6):
 * Sole owner of bound Git workspace status, working-tree diff, and checkpoints
 * (per-conversation status, diff, hooks and operation feedback).
 * Drawer visibility is owned by `useLayoutStore`.
 */
import { create } from "zustand";
import type {
  GitCheckpoint,
  WorkspaceBinding,
  WorkspaceHookSummary,
  WorkspaceStatus,
} from "@/core/bindings";
import { ipc } from "@/core/transport";

/**
 * Backend `get_workspace_status` returns `{ rootPath: "", ... }` when a conversation
 * has no bound workspace. Only treat a workspace as bound when `rootPath` is non-empty.
 */
export function isWorkspaceBound(status: WorkspaceStatus | null): boolean {
  return Boolean(status?.rootPath?.trim());
}

/**
 * Validates a Git branch name before calling `create_git_worktree`.
 * Rejects empty names, whitespace, `..`, `@{`, leading `-` or `/`, trailing `/` or `.lock`,
 * and Git ref forbidden punctuation (`~`, `^`, `:`, `?`, `*`, `[`, `\`).
 */
export function validateBranchName(raw: string): boolean {
  const name = raw.trim();
  if (!name || name.length > 120) return false;
  if (/\s/.test(name)) return false;
  if (name.startsWith("-") || name.startsWith("/") || name.endsWith("/")) {
    return false;
  }
  if (name.startsWith(".") || name.endsWith(".") || name.endsWith(".lock")) {
    return false;
  }
  if (
    name.includes("..") ||
    name.includes("//") ||
    name.includes("@{") ||
    /[~^:?*[\\\x00-\x1f\x7f]/.test(name)
  ) {
    return false;
  }
  return true;
}

interface WorkspaceSnapshot {
  creation: { path: string; dismissed: boolean } | null;
  status: WorkspaceStatus | null;
  diffText: string;
  hooks: WorkspaceHookSummary[];
  loadingStatus: boolean;
  loadingDiff: boolean;
  loadingHooks: boolean;
  mutating: boolean;
  /** The raw failure, rendered through `describeAppError` so coded errors show localized copy. */
  error: unknown;
}

interface WorkspaceStoreState {
  byConversation: Record<string, WorkspaceSnapshot>;
  recordCreation: (conversationId: string, path: string) => boolean;
  dismissCreation: (conversationId: string) => void;
  refreshStatus: (conversationId: string) => Promise<WorkspaceStatus | null>;
  refreshDiff: (conversationId: string) => Promise<string | null>;
  refreshHooks: (conversationId: string) => Promise<WorkspaceHookSummary[]>;
  approveHooks: (
    conversationId: string,
    configSha256: string,
  ) => Promise<boolean>;
  /**
   * The stored binding, or null when it was not changed (the error is on the snapshot).
   * A stored binding can carry `cleanupError`: the switch happened, a later cleanup did not.
   */
  bindWorkspace: (
    conversationId: string,
    workspaceRoot: string | null,
  ) => Promise<WorkspaceBinding | null>;
  createWorktree: (
    conversationId: string,
    branchName: string,
  ) => Promise<boolean>;
  /** Runs `git init` in the bound plain folder (no commit) so turns get checkpoints. */
  initGit: (conversationId: string) => Promise<boolean>;
  createCheckpoint: (
    conversationId: string,
    label: string,
  ) => Promise<GitCheckpoint | null>;
  rollbackCheckpoint: (
    conversationId: string,
    checkpointId: string,
  ) => Promise<boolean>;
}

const EMPTY_WORKSPACE: WorkspaceSnapshot = {
  creation: null,
  status: null, diffText: "", hooks: [], loadingStatus: false, loadingDiff: false,
  loadingHooks: false, mutating: false, error: null,
};

export function useWorkspaceSnapshot(conversationId: string | null) {
  return useWorkspaceStore((state) => conversationId ? state.byConversation[conversationId] ?? EMPTY_WORKSPACE : EMPTY_WORKSPACE);
}

export const useWorkspaceStore = create<WorkspaceStoreState>((set, get) => {
  const versions = new Map<string, number>();
  const update = (conversationId: string, patch: Partial<WorkspaceSnapshot>) => {
    set((state) => ({ byConversation: {
      ...state.byConversation,
      [conversationId]: { ...state.byConversation[conversationId] ?? EMPTY_WORKSPACE, ...patch },
    } }));
  };
  // Each resource owns its completion order; late reads cannot replace newer data.
  const beginRead = (conversationId: string, resource: string) => {
    const key = JSON.stringify([conversationId, resource]);
    const version = (versions.get(key) ?? 0) + 1;
    versions.set(key, version);
    return (patch: Partial<WorkspaceSnapshot>) => {
      if (versions.get(key) === version) update(conversationId, patch);
    };
  };
  const invalidateReads = (conversationId: string) => {
    for (const resource of ["status", "diff", "hooks"]) beginRead(conversationId, resource);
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
      if (!conversationId) {
        return null;
      }
      const finish = beginRead(conversationId, "status");
      update(conversationId, { loadingStatus: true, error: null });
      try {
        const status = await ipc.getWorkspaceStatus(conversationId);
        finish({ status, loadingStatus: false });
        return status;
      } catch (err) {
        finish({
          status: null,
          loadingStatus: false,
          error: err,
        });
        return null;
      }
    },

    async refreshDiff(conversationId) {
      if (!conversationId) {
        return null;
      }
      const finish = beginRead(conversationId, "diff");
      update(conversationId, { loadingDiff: true, error: null });
      try {
        const diffText = await ipc.getGitDiff(conversationId);
        finish({ diffText, loadingDiff: false });
        return diffText;
      } catch (err) {
        finish({
          loadingDiff: false,
          error: err,
        });
        return null;
      }
    },

    async refreshHooks(conversationId) {
      if (!conversationId) {
        return [];
      }
      const finish = beginRead(conversationId, "hooks");
      update(conversationId, { loadingHooks: true });
      try {
        const hooks = await ipc.listWorkspaceHooks(conversationId);
        finish({ hooks, loadingHooks: false });
        return hooks;
      } catch (err) {
        finish({
          hooks: [],
          loadingHooks: false,
          error: err,
        });
        return [];
      }
    },

    async approveHooks(conversationId, configSha256) {
      if (!conversationId || !configSha256.trim()) return false;
      update(conversationId, { mutating: true, error: null });
      try {
        const hooks = await ipc.approveWorkspaceHooks(
          conversationId,
          configSha256.trim(),
        );
        update(conversationId, { hooks, mutating: false });
        return true;
      } catch (err) {
        update(conversationId, {
          mutating: false,
          error: err,
        });
        return false;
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
      invalidateReads(conversationId);
      update(conversationId, { ...EMPTY_WORKSPACE, mutating: true });
      // refreshStatus records its own failure on the snapshot; the binding is stored either way.
      if (normalized) await get().refreshStatus(conversationId);
      else update(conversationId, { status: null, diffText: "" });
      update(conversationId, { mutating: false });
      return bound;
    },

    async createWorktree(conversationId, branchName) {
      if (!conversationId) return false;
      const trimmed = branchName.trim();
      if (!validateBranchName(trimmed)) {
        return false;
      }
      update(conversationId, { mutating: true, error: null });
      try {
        await ipc.createGitWorktree(conversationId, trimmed);
        invalidateReads(conversationId);
        update(conversationId, { ...EMPTY_WORKSPACE, mutating: true });
        await get().refreshStatus(conversationId);
        update(conversationId, { mutating: false });
        return true;
      } catch (err) {
        update(conversationId, {
          mutating: false,
          error: err,
        });
        return false;
      }
    },

    async initGit(conversationId) {
      if (!conversationId) return false;
      update(conversationId, { mutating: true, error: null });
      try {
        await ipc.initWorkspaceGit(conversationId);
        invalidateReads(conversationId);
        await get().refreshStatus(conversationId);
        update(conversationId, { mutating: false });
        return true;
      } catch (err) {
        update(conversationId, {
          mutating: false,
          error: err,
        });
        return false;
      }
    },

    async createCheckpoint(conversationId, label) {
      if (!conversationId) return null;
      const trimmed = label.trim();
      if (!trimmed) return null;
      update(conversationId, { mutating: true, error: null });
      try {
        const created = await ipc.createCheckpoint(conversationId, trimmed);
        await get().refreshStatus(conversationId);
        update(conversationId, { mutating: false });
        return created;
      } catch (err) {
        update(conversationId, {
          mutating: false,
          error: err,
        });
        return null;
      }
    },

    async rollbackCheckpoint(conversationId, checkpointId) {
      if (!conversationId || !checkpointId) return false;
      update(conversationId, { mutating: true, error: null });
      try {
        await ipc.rollbackCheckpoint(conversationId, checkpointId);
        await Promise.all([
          get().refreshStatus(conversationId),
          get().refreshDiff(conversationId),
        ]);
        update(conversationId, { mutating: false });
        return true;
      } catch (err) {
        update(conversationId, {
          mutating: false,
          error: err,
        });
        return false;
      }
    },
  };
});

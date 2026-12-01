/**
 * Single Source of Truth (M12 #6):
 * Sole owner of bound Git workspace status, working-tree diff, checkpoints,
 * and detected external CLI tools (`status`, `diffText`, `externalClis`).
 * Drawer visibility is owned by `useLayoutStore`.
 */
import { create } from "zustand";
import type {
  ExternalCliTool,
  GitCheckpoint,
  WorkspaceHookSummary,
  WorkspaceStatus,
} from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { ipc } from "@/core/transport";

export interface UnifiedDiffStats {
  filesChanged: number;
  additions: number;
  deletions: number;
}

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

/**
 * Pure parser for unified `git diff` output stats (+additions / -deletions / changed file count).
 */
export function parseUnifiedDiffStats(diffText: string): UnifiedDiffStats {
  if (!diffText.trim()) {
    return { filesChanged: 0, additions: 0, deletions: 0 };
  }
  const lines = diffText.split(/\r?\n/);
  let gitHeaders = 0;
  let plusHeaders = 0;
  let additions = 0;
  let deletions = 0;

  for (const line of lines) {
    if (line.startsWith("diff --git ")) {
      gitHeaders += 1;
      continue;
    }
    if (line.startsWith("+++ ")) {
      plusHeaders += 1;
      continue;
    }
    if (line.startsWith("--- ")) {
      continue;
    }
    if (line.startsWith("+")) {
      additions += 1;
    } else if (line.startsWith("-")) {
      deletions += 1;
    }
  }

  return {
    filesChanged: gitHeaders > 0 ? gitHeaders : plusHeaders,
    additions,
    deletions,
  };
}

interface WorkspaceStoreState {
  status: WorkspaceStatus | null;
  diffText: string;
  externalClis: ExternalCliTool[];
  hooks: WorkspaceHookSummary[];
  loadingStatus: boolean;
  loadingDiff: boolean;
  loadingHooks: boolean;
  mutating: boolean;
  error: string | null;
  notice: string | null;

  clearFeedback: () => void;
  refreshStatus: (conversationId: string) => Promise<WorkspaceStatus | null>;
  refreshDiff: (conversationId: string) => Promise<string | null>;
  refreshHooks: (conversationId: string) => Promise<WorkspaceHookSummary[]>;
  approveHooks: (
    conversationId: string,
    configSha256: string,
  ) => Promise<boolean>;
  bindWorkspace: (
    conversationId: string,
    workspaceRoot: string | null,
  ) => Promise<boolean>;
  createWorktree: (
    conversationId: string,
    branchName: string,
  ) => Promise<boolean>;
  createCheckpoint: (
    conversationId: string,
    label: string,
  ) => Promise<GitCheckpoint | null>;
  rollbackCheckpoint: (
    conversationId: string,
    checkpointId: string,
  ) => Promise<boolean>;
  probeExternalClis: () => Promise<ExternalCliTool[]>;
}

export const useWorkspaceStore = create<WorkspaceStoreState>((set, get) => ({
  status: null,
  diffText: "",
  externalClis: [],
  hooks: [],
  loadingStatus: false,
  loadingDiff: false,
  loadingHooks: false,
  mutating: false,
  error: null,
  notice: null,

  clearFeedback() {
    set({ error: null, notice: null });
  },

  async refreshStatus(conversationId) {
    if (!conversationId) {
      set({ status: null });
      return null;
    }
    set({ loadingStatus: true, error: null });
    try {
      const status = await ipc.getWorkspaceStatus(conversationId);
      set({ status, loadingStatus: false });
      return status;
    } catch (err) {
      set({
        status: null,
        loadingStatus: false,
        error: extractErrorMessage(err),
      });
      return null;
    }
  },

  async refreshDiff(conversationId) {
    if (!conversationId) {
      set({ diffText: "" });
      return null;
    }
    set({ loadingDiff: true, error: null });
    try {
      const diffText = await ipc.getGitDiff(conversationId);
      set({ diffText, loadingDiff: false });
      return diffText;
    } catch (err) {
      set({
        loadingDiff: false,
        error: extractErrorMessage(err),
      });
      return null;
    }
  },

  async refreshHooks(conversationId) {
    if (!conversationId) {
      set({ hooks: [] });
      return [];
    }
    set({ loadingHooks: true });
    try {
      const hooks = await ipc.listWorkspaceHooks(conversationId);
      set({ hooks, loadingHooks: false });
      return hooks;
    } catch (err) {
      set({
        hooks: [],
        loadingHooks: false,
        error: extractErrorMessage(err),
      });
      return [];
    }
  },

  async approveHooks(conversationId, configSha256) {
    if (!conversationId || !configSha256.trim()) return false;
    set({ mutating: true, error: null, notice: null });
    try {
      const hooks = await ipc.approveWorkspaceHooks(
        conversationId,
        configSha256.trim(),
      );
      set({ hooks, mutating: false });
      return true;
    } catch (err) {
      set({
        mutating: false,
        error: extractErrorMessage(err),
      });
      return false;
    }
  },

  async bindWorkspace(conversationId, workspaceRoot) {
    if (!conversationId) return false;
    const normalized = workspaceRoot ? workspaceRoot.trim() : null;
    set({ mutating: true, error: null, notice: null });
    try {
      await ipc.bindWorkspace(conversationId, normalized || null);
      if (normalized) {
        await get().refreshStatus(conversationId);
      } else {
        set({ status: null, diffText: "" });
      }
      set({ mutating: false });
      return true;
    } catch (err) {
      set({
        mutating: false,
        error: extractErrorMessage(err),
      });
      return false;
    }
  },

  async createWorktree(conversationId, branchName) {
    if (!conversationId) return false;
    const trimmed = branchName.trim();
    if (!validateBranchName(trimmed)) {
      return false;
    }
    set({ mutating: true, error: null, notice: null });
    try {
      await ipc.createGitWorktree(conversationId, trimmed);
      await get().refreshStatus(conversationId);
      set({ mutating: false });
      return true;
    } catch (err) {
      set({
        mutating: false,
        error: extractErrorMessage(err),
      });
      return false;
    }
  },

  async createCheckpoint(conversationId, label) {
    if (!conversationId) return null;
    const trimmed = label.trim();
    if (!trimmed) return null;
    set({ mutating: true, error: null, notice: null });
    try {
      const created = await ipc.createCheckpoint(conversationId, trimmed);
      await get().refreshStatus(conversationId);
      set({ mutating: false });
      return created;
    } catch (err) {
      set({
        mutating: false,
        error: extractErrorMessage(err),
      });
      return null;
    }
  },

  async rollbackCheckpoint(conversationId, checkpointId) {
    if (!conversationId || !checkpointId) return false;
    set({ mutating: true, error: null, notice: null });
    try {
      await ipc.rollbackCheckpoint(conversationId, checkpointId);
      await Promise.all([
        get().refreshStatus(conversationId),
        get().refreshDiff(conversationId),
      ]);
      set({ mutating: false });
      return true;
    } catch (err) {
      set({
        mutating: false,
        error: extractErrorMessage(err),
      });
      return false;
    }
  },

  async probeExternalClis() {
    try {
      const tools = await ipc.probeExternalClis();
      set({ externalClis: tools });
      return tools;
    } catch (err) {
      set({ error: extractErrorMessage(err) });
      return [];
    }
  },
}));

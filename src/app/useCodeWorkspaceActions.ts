import { useCallback, useEffect, useMemo, useState } from "react";
import type {
  ConversationTreeView,
  GlobalConfig,
  PermissionMode,
  WorkflowState,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import { useI18n } from "@/core/i18n";
import { extractPreviewableArtifacts } from "@/core/markdown";
import { cyclePermissionMode } from "@/core/permissionHelpers";
import { ipc, isLocalGatewayUrl } from "@/core/transport";
import { isImeComposing } from "@/ui/ime";
import { useWorkspaceStore } from "@/features/workspace/store";
import { useWorkflowStore } from "@/features/workflows/store";
import { shouldAutoCollapsePeerPane } from "@/app/useLayoutOverlays";

export type SplitPaneTab =
  | "diff"
  | "browser"
  | "preview"
  | "terminal"
  | "desktop";

export const GROUNDING_WARNINGS_STORAGE_KEY = "noexp-grounding-warnings-v1";
export const MAX_PERSISTED_GROUNDING_MESSAGES = 200;

interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

function getDefaultStorage(): StorageLike | null {
  try {
    return typeof window !== "undefined" && window.localStorage
      ? window.localStorage
      : null;
  } catch (err) {
    console.warn("[noexp/grounding] localStorage unavailable:", err);
    return null;
  }
}

export function loadPersistedGroundingWarnings(
  storage: StorageLike | null = getDefaultStorage(),
): Record<string, string[]> {
  if (!storage) return {};
  try {
    const raw = storage.getItem(GROUNDING_WARNINGS_STORAGE_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return {};
    }
    const out: Record<string, string[]> = {};
    for (const [msgId, list] of Object.entries(parsed as Record<string, unknown>)) {
      if (typeof msgId !== "string" || !msgId.trim() || !Array.isArray(list)) {
        continue;
      }
      const clean = list.filter(
        (item): item is string => typeof item === "string" && item.trim().length > 0,
      );
      if (clean.length > 0) {
        out[msgId] = clean;
      }
    }
    return out;
  } catch (err) {
    console.warn("[noexp/grounding] failed to load persisted warnings:", err);
    return {};
  }
}

export function savePersistedGroundingWarnings(
  warningsByMessage: Record<string, string[]>,
  storage: StorageLike | null = getDefaultStorage(),
  maxEntries = MAX_PERSISTED_GROUNDING_MESSAGES,
): Record<string, string[]> {
  const entries = Object.entries(warningsByMessage).filter(
    ([id, list]) => id.trim().length > 0 && list.length > 0,
  );
  const bounded =
    entries.length > maxEntries
      ? Object.fromEntries(entries.slice(entries.length - maxEntries))
      : Object.fromEntries(entries);
  if (storage) {
    try {
      storage.setItem(GROUNDING_WARNINGS_STORAGE_KEY, JSON.stringify(bounded));
    } catch (err) {
      console.warn("[noexp/grounding] failed to persist warnings:", err);
    }
  }
  return bounded;
}

export interface UseCodeWorkspaceActionsParams {
  activeConvId: string | null;
  treeView: ConversationTreeView | null;
  config: GlobalConfig | null;
  anyDrawerOpen: boolean;
  isCompactViewport: boolean;
  splitOpen: boolean;
  splitTab: SplitPaneTab;
  spacesCount: number;
  setSplitTab: (tab: SplitPaneTab) => void;
  setSplitOpen: (open: boolean) => void;
  setSidebarOpen: (open: boolean) => void;
  closeAllOverlays: () => void;
  handleAllocateSpace: () => Promise<void>;
  onRefreshConversation: (conversationId: string) => Promise<void>;
  showToast: (text: string) => void;
}

/**
 * Encapsulates per-conversation permission mode switching, global Shift+Tab cycle,
 * active local workspace metadata, split-pane toggle, and derived view helpers —
 * keeping App.tsx comfortably below the Rule 10 line ceiling.
 */
export function useCodeWorkspaceActions({
  activeConvId,
  treeView,
  config,
  anyDrawerOpen,
  isCompactViewport,
  splitOpen,
  splitTab,
  spacesCount,
  setSplitTab,
  setSplitOpen,
  setSidebarOpen,
  closeAllOverlays,
  handleAllocateSpace,
  onRefreshConversation,
  showToast,
}: UseCodeWorkspaceActionsParams) {
  const { t } = useI18n();
  const workspaceStatus = useWorkspaceStore((s) => s.status);
  const refreshWorkspaceStatus = useWorkspaceStore((s) => s.refreshStatus);
  const workflowByConversation = useWorkflowStore(
    (s) => s.workflowByConversation,
  );
  const workflowMutating = useWorkflowStore((s) => s.mutating);
  const refreshWorkflow = useWorkflowStore((s) => s.refreshWorkflow);
  const approveWorkflowPlan = useWorkflowStore((s) => s.approveWorkflowPlan);
  const advanceWorkflowStage = useWorkflowStore((s) => s.advanceWorkflowStage);

  const [groundingWarningsByMessage, setGroundingWarningsByMessage] = useState<
    Record<string, string[]>
  >(() => loadPersistedGroundingWarnings());

  const activeWorkflow: WorkflowState | null = activeConvId
    ? (workflowByConversation[activeConvId] ?? null)
    : null;

  useEffect(() => {
    if (!activeConvId) return;
    void refreshWorkflow(activeConvId);
  }, [activeConvId, refreshWorkflow]);

  const handleGroundingWarnings = useCallback(
    (messageId: string, warnings: string[]) => {
      if (!messageId) return;
      const clean = warnings.filter((w) => typeof w === "string" && w.trim().length > 0);
      setGroundingWarningsByMessage((prev) => {
        if (clean.length === 0) {
          if (!(messageId in prev)) return prev;
          const rest = { ...prev };
          delete rest[messageId];
          return savePersistedGroundingWarnings(rest);
        }
        return savePersistedGroundingWarnings({
          ...prev,
          [messageId]: clean,
        });
      });
    },
    [],
  );

  const handleRunFinishedForConv = useCallback(
    (conversationId: string) => {
      void refreshWorkflow(conversationId);
      void refreshWorkspaceStatus(conversationId);
    },
    [refreshWorkflow, refreshWorkspaceStatus],
  );

  const handleWorkflowChanged = useCallback(
    (_workflow?: WorkflowState) => {
      if (!activeConvId) return;
      void onRefreshConversation(activeConvId);
      void refreshWorkspaceStatus(activeConvId);
    },
    [activeConvId, onRefreshConversation, refreshWorkspaceStatus],
  );

  const handleApproveInlinePlan = useCallback(async () => {
    if (!activeConvId) return;
    const updated = await approveWorkflowPlan(activeConvId);
    if (updated) {
      handleWorkflowChanged(updated);
      showToast(t("wf.planApprovedNotice"));
    }
  }, [activeConvId, approveWorkflowPlan, handleWorkflowChanged, showToast, t]);

  const handleCancelInlinePlan = useCallback(async () => {
    if (!activeConvId) return;
    const updated = await advanceWorkflowStage(activeConvId, "cancelled");
    if (updated) {
      handleWorkflowChanged(updated);
    }
  }, [activeConvId, advanceWorkflowStage, handleWorkflowChanged]);

  const activePermissionMode: PermissionMode =
    treeView?.conversation.permissionMode ??
    config?.defaultPermissionMode ??
    "supervised";

  const activeWorkspaceCwd =
    workspaceStatus?.worktreePath ||
    workspaceStatus?.rootPath ||
    treeView?.conversation.worktreePath ||
    treeView?.conversation.workspaceRoot ||
    null;

  const activeWorkspaceBranch = workspaceStatus?.branch ?? null;
  const workspaceDirtyCount = workspaceStatus?.dirtyCount ?? 0;

  const gatewayConnected = useMemo(() => {
    if (!config) return false;
    return (
      Boolean(config.hasApiKey || config.apiKey.trim()) ||
      isLocalGatewayUrl(config.gatewayBaseUrl)
    );
  }, [config]);

  const gatewayHostLabel = useMemo(() => {
    if (!config?.gatewayBaseUrl) return "";
    try {
      return new URL(config.gatewayBaseUrl).host;
    } catch {
      return config.gatewayBaseUrl;
    }
  }, [config?.gatewayBaseUrl]);

  const conversationArtifacts = useMemo(() => {
    const out: ArtifactPreview[] = [];
    for (const node of treeView?.activePath ?? []) {
      if (node.role === "assistant") {
        out.push(...extractPreviewableArtifacts(node.content, node.id));
      }
    }
    return out;
  }, [treeView?.activePath]);

  const handleChangePermissionMode = useCallback(
    async (nextMode: PermissionMode) => {
      if (!activeConvId) return;
      try {
        await ipc.setConversationPermission(activeConvId, nextMode);
        await onRefreshConversation(activeConvId);
        showToast(
          t("perm.cycleTooltip", {
            mode: t(`perm.mode.${nextMode}`),
          }),
        );
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err);
        showToast(message);
      }
    },
    [activeConvId, onRefreshConversation, showToast, t],
  );

  const handleToggleSplit = useCallback(
    (requestedTab?: SplitPaneTab) => {
      const openSplit = (tabToOpen: SplitPaneTab) => {
        setSplitTab(tabToOpen);
        setSplitOpen(true);
        const narrowThreePane =
          isCompactViewport ||
          (typeof window !== "undefined" &&
            shouldAutoCollapsePeerPane(window.innerWidth));
        if (narrowThreePane) {
          setSidebarOpen(false);
          if (isCompactViewport) closeAllOverlays();
        }
        if (tabToOpen === "browser" && spacesCount === 0) {
          void handleAllocateSpace();
        }
      };

      if (!requestedTab) {
        if (splitOpen) {
          setSplitOpen(false);
        } else {
          openSplit(splitTab);
        }
        return;
      }
      if (splitOpen && splitTab === requestedTab) {
        setSplitOpen(false);
      } else {
        openSplit(requestedTab);
      }
    },
    [
      closeAllOverlays,
      handleAllocateSpace,
      isCompactViewport,
      setSidebarOpen,
      setSplitOpen,
      setSplitTab,
      spacesCount,
      splitOpen,
      splitTab,
    ],
  );

  // Global Shift+Tab shortcut when focus is not inside an editable form control
  // (Composer handles Shift+Tab directly when focus is inside the chat textarea).
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (isImeComposing(e) || anyDrawerOpen || !activeConvId) return;
      if (e.key !== "Tab" || !e.shiftKey || e.metaKey || e.ctrlKey || e.altKey) {
        return;
      }
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "TEXTAREA" ||
          target.tagName === "INPUT" ||
          target.tagName === "SELECT" ||
          target.isContentEditable)
      ) {
        return;
      }
      e.preventDefault();
      void handleChangePermissionMode(cyclePermissionMode(activePermissionMode));
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [activeConvId, activePermissionMode, anyDrawerOpen, handleChangePermissionMode]);

  return {
    activePermissionMode,
    activeWorkspaceCwd,
    activeWorkspaceBranch,
    workspaceDirtyCount,
    activeWorkflow,
    workflowMutating,
    groundingWarningsByMessage,
    gatewayConnected,
    gatewayHostLabel,
    conversationArtifacts,
    handleChangePermissionMode,
    handleToggleSplit,
    handleGroundingWarnings,
    handleRunFinishedForConv,
    handleWorkflowChanged,
    handleApproveInlinePlan,
    handleCancelInlinePlan,
  };
}

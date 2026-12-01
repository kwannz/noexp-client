import { useCallback, useEffect, useMemo } from "react";
import type {
  ConversationTreeView,
  GlobalConfig,
  PermissionMode,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import { useI18n } from "@/core/i18n";
import { extractPreviewableArtifacts } from "@/core/markdown";
import { cyclePermissionMode } from "@/core/permissionHelpers";
import { ipc, isLocalGatewayUrl } from "@/core/transport";
import { isImeComposing } from "@/ui/ime";
import { useWorkspaceStore } from "@/features/workspace/store";

export type SplitPaneTab = "browser" | "preview" | "terminal";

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
        if (isCompactViewport) {
          setSidebarOpen(false);
          closeAllOverlays();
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
    gatewayConnected,
    gatewayHostLabel,
    conversationArtifacts,
    handleChangePermissionMode,
    handleToggleSplit,
  };
}

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type {
  ConversationTreeView,
  ConversationWorkspaceCreatedPayload,
  GlobalConfig,
  PermissionMode,
  WorkflowState,
} from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import type { ShowToast } from "@/core/errors";
import { cyclePermissionMode } from "@/core/permissionHelpers";
import { ipc, isGatewayConfigured } from "@/core/transport";
import { isImeComposing } from "@/ui/ime";
import { refreshOpenChatTree } from "@/app/refreshChatTree";
import { openSettingsForGateway } from "@/app/toolRegistry";
import { useChatStore } from "@/features/chat/store";
import { useWorkspaceStore, useWorkspaceSnapshot } from "@/features/workspace/store";
import { useWorkflowStore } from "@/features/workflows/store";
import { shouldAutoCollapsePeerPane, type SplitPaneTab } from "@/core/layoutModel";
import { logWarn } from "@/core/log";


export const GROUNDING_WARNINGS_STORAGE_KEY = "noexp-grounding-warnings-v1";
const MAX_PERSISTED_GROUNDING_MESSAGES = 200;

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
    logWarn("grounding", "local_storage_unavailable", err);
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
    logWarn("grounding", "load_persisted_warnings_failed", err);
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
      logWarn("grounding", "persist_warnings_failed", err);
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
  handleAllocateSpace: () => Promise<unknown>;
  onRefreshConversation: (conversationId: string) => Promise<void>;
  showToast: ShowToast;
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
  const currentWorkspace = useRef({ activeConvId, onRefreshConversation, showToast });
  currentWorkspace.current = { activeConvId, onRefreshConversation, showToast };
  const handleWorkspaceCreated = useCallback((event: ConversationWorkspaceCreatedPayload) => {
    const store = useWorkspaceStore.getState();
    const trees = useChatStore.getState().trees;
    const owner = trees[event.conversationId]?.conversation.workspaceOwnerId ?? event.conversationId;
    const recipients = new Set([event.conversationId]);
    for (const { conversation } of Object.values(trees)) {
      if ((conversation.workspaceOwnerId ?? conversation.id) === owner) recipients.add(conversation.id);
    }
    for (const id of recipients) {
      if (!store.recordCreation(id, event.workspaceRoot)) continue;
      void store.refreshStatus(id);
      void refreshOpenChatTree(id).catch((err) => {
        currentWorkspace.current.showToast(err, "error");
      });
    }
  }, []);
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void ipc.listen("conversation:workspace_created", (event) => {
      if (!disposed) handleWorkspaceCreated(event);
    }).then((stop) => { if (disposed) stop(); else unlisten = stop; },
      (reason: unknown) => { if (!disposed) currentWorkspace.current.showToast(reason, "error"); });
    return () => { disposed = true; unlisten?.(); };
  }, [handleWorkspaceCreated]);
  const { status: workspaceStatus } = useWorkspaceSnapshot(activeConvId);
  const refreshWorkspaceStatus = useWorkspaceStore((s) => s.refreshStatus);
  const workflowByConversation = useWorkflowStore(
    (s) => s.workflowByConversation,
  );
  const workflowMutating = useWorkflowStore((s) => s.mutating);
  const refreshWorkflow = useWorkflowStore((s) => s.refreshWorkflow);
  const approveWorkflowPlan = useWorkflowStore((s) => s.approveWorkflowPlan);
  const runApprovedWorkflow = useWorkflowStore((s) => s.runApprovedWorkflow);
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
    // Approve the revision the inline card shows; a plan changed since is refused.
    if (!activeWorkflow) return;
    const updated = await approveWorkflowPlan(activeWorkflow);
    if (updated) {
      handleWorkflowChanged(updated);
      showToast(t("wf.planApprovedNotice"));
    } else {
      showToast(useWorkflowStore.getState().error, "error");
    }
  }, [activeWorkflow, approveWorkflowPlan, handleWorkflowChanged, showToast, t]);

  /**
   * CREAO-12: `/workflow run`. Runs the conversation's stored plan when it is approved and not yet
   * started. Answers "review" when the caller should open Workflows (no approved plan, or the run
   * was refused, with the reason shown), "handled" otherwise.
   */
  const handleRunApprovedPlan = useCallback(
    async (conversationId: string): Promise<"review" | "handled"> => {
      if (!isGatewayConfigured(config)) {
        openSettingsForGateway();
        return "handled";
      }
      const plan = await refreshWorkflow(conversationId);
      if (!plan) {
        showToast(useWorkflowStore.getState().error, "error");
        return "handled";
      }
      if (plan.stage !== "execute") {
        showToast(t("wf.runNeedsApproval"), "info");
        return "review";
      }
      // The chat loads the reply from the run's own events; reloading the open tree here, while
      // the reply streams, would apply its first text twice.
      const updated = await runApprovedWorkflow(plan);
      if (!updated) {
        showToast(useWorkflowStore.getState().error, "error");
        return "review";
      }
      showToast(t("wf.runStarted"));
      return "handled";
    },
    [config, refreshWorkflow, runApprovedWorkflow, showToast, t],
  );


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
    "collaborate";

  const workspaceConversation = treeView?.conversation.id === activeConvId ? treeView.conversation : null;
  const activeWorkspaceCwd =
    workspaceStatus?.worktreePath ||
    workspaceStatus?.rootPath ||
    workspaceConversation?.worktreePath ||
    workspaceConversation?.workspaceRoot ||
    null;

  const activeWorkspaceBranch = workspaceStatus?.branch ?? null;

  const gatewayConnected = useMemo(() => isGatewayConfigured(config), [config]);

  const gatewayHostLabel = useMemo(() => {
    if (!config?.gatewayBaseUrl) return "";
    try {
      return new URL(config.gatewayBaseUrl).host;
    } catch {
      return config.gatewayBaseUrl;
    }
  }, [config?.gatewayBaseUrl]);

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
        showToast(err, "error");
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
    handleWorkspaceCreated,
    activePermissionMode,
    activeWorkspaceCwd,
    activeWorkspaceBranch,
    activeWorkflow,
    workflowMutating,
    groundingWarningsByMessage,
    gatewayConnected,
    gatewayHostLabel,
    handleChangePermissionMode,
    handleToggleSplit,
    handleGroundingWarnings,
    handleRunFinishedForConv,
    handleWorkflowChanged,
    handleApproveInlinePlan,
    handleRunApprovedPlan,
    handleCancelInlinePlan,
  };
}

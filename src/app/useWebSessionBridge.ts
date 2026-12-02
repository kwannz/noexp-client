import {
  useCallback,
  useEffect,
  useState,
  type RefObject,
} from "react";
import { isTauriRuntime } from "@/core/transport";
import { subscribeTransportResync } from "@/core/transport/httpShell";
import { refreshOpenChatTree } from "@/app/refreshChatTree";
import { useChatStore } from "@/features/chat/store";
import { usePendingAsks } from "@/features/ask/store";
import { useWorkflowStore } from "@/features/workflows/store";
import { useWorkspaceStore } from "@/features/workspace/store";
import { logWarn } from "@/core/log";

export interface UseWebSessionBridgeOptions {
  activeConvIdRef: RefObject<string | null>;
  /** Reads the open browser sessions again; a failure is shown in the browser pane. */
  loadSpaces: () => Promise<void>;
}

export function useWebSessionBridge({
  activeConvIdRef,
  loadSpaces,
}: UseWebSessionBridgeOptions) {
  const [bootstrapNonce, setBootstrapNonce] = useState(0);

  const reloadSession = useCallback(() => {
    setBootstrapNonce((n) => n + 1);
  }, []);

  // Web shell SSE reconnect / system:lagged resync (sessions are issued automatically, ADR-011)
  useEffect(() => {
    if (isTauriRuntime()) return;
    const unsubResync = subscribeTransportResync(() => {
      const convId = activeConvIdRef.current;
      for (const id of Object.keys(useChatStore.getState().trees)) {
        void refreshOpenChatTree(id).catch((err) => {
          logWarn("resync", "refresh_conversation_tree_failed", err);
        });
      }
      if (convId) {
        void useWorkflowStore
          .getState()
          .refreshWorkflow(convId)
          .catch((err) => {
            logWarn("resync", "refresh_workflow_state_failed", err);
          });
        void useWorkspaceStore
          .getState()
          .refreshStatus(convId)
          .catch((err) => {
            logWarn("resync", "refresh_workspace_status_failed", err);
          });
      }
      void useWorkflowStore
        .getState()
        .refreshBackgroundJobs()
        .catch((err) => {
          logWarn("resync", "refresh_background_jobs_failed", err);
        });
      void usePendingAsks.getState().load();
      void loadSpaces();
    });

    return () => {
      unsubResync();
    };
  }, [activeConvIdRef, loadSpaces]);

  return {
    bootstrapNonce,
    reloadSession,
  };
}

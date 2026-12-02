import {
  useCallback,
  useEffect,
  useState,
  type RefObject,
} from "react";
import type { ErrorHotspot } from "@/core/bindings";
import {
  buildFeedbackPrefill,
  type ThreePartErrorView,
  type ReportContext,
} from "@/core/errors";
import { useLayoutStore } from "@/core/layoutStore";
import { useRunStore } from "@/core/runStore";
import { isTauriRuntime } from "@/core/transport";
import { subscribeTransportResync } from "@/core/transport/httpShell";
import { refreshOpenChatTree } from "@/app/refreshChatTree";
import { useChatStore } from "@/features/chat/store";
import { usePendingAsks } from "@/features/ask/store";
import { useDiagnosticsStore } from "@/features/diagnostics/store";
import { useFeedbackStore } from "@/features/feedback/store";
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

  const handleReportErrorView = useCallback(
    (view: ThreePartErrorView) => {
      const owner = view.runId ? useRunStore.getState().runs[view.runId]?.conversationId
        ?? useDiagnosticsStore.getState().events.find((event) => event.runId === view.runId)?.conversationId : null;
      useLayoutStore.getState().openDiagnosticsTab("feedback");
      void useFeedbackStore
        .getState()
        .prepareFromError(
          buildFeedbackPrefill(view, view.runId, owner),
        );
    },
    [],
  );

  const handleReportFromDiagnostics = useCallback(
    (prefill: ReportContext) => {
      useLayoutStore.getState().openDiagnosticsTab("feedback");
      void useFeedbackStore.getState().prepareFromError({
        title: prefill.errorCode ? `[${prefill.errorCode}]` : "",
        ...prefill,
      });
    },
    [],
  );

  const handleReportHotspot = useCallback(
    (hotspot: ErrorHotspot) => {
      useLayoutStore.getState().openDiagnosticsTab("feedback");
      const loc = hotspot.sourceFile
        ? `${hotspot.sourceFile}${hotspot.sourceLine ? `:${hotspot.sourceLine}` : ""}`
        : (hotspot.modulePath ?? "");
      void useFeedbackStore.getState().prepareFromError({
        title: `[${hotspot.errorCode}]${loc ? ` (${loc})` : ""}`,
        errorCode: hotspot.errorCode,
        sourceFile: hotspot.sourceFile ?? null,
        sourceLine: hotspot.sourceLine ?? null,
        modulePath: hotspot.modulePath ?? null,
        tags: ["hotspot"],
      });
    },
    [],
  );

  const handleInspectHotspot = useCallback((_hotspot: ErrorHotspot) => {
    useLayoutStore.getState().openDiagnosticsTab("trace");
    void useDiagnosticsStore.getState().loadForRun(null);
  }, []);

  const handleOpenFeedbackInbox = useCallback(() => {
    useLayoutStore.getState().openDiagnosticsTab("feedback");
    void useFeedbackStore.getState().prepareInbox();
  }, []);

  return {
    bootstrapNonce,
    reloadSession,
    handleReportErrorView,
    handleReportFromDiagnostics,
    handleReportHotspot,
    handleInspectHotspot,
    handleOpenFeedbackInbox,
  };
}

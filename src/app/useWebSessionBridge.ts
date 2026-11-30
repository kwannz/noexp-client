import {
  useCallback,
  useEffect,
  useState,
  type Dispatch,
  type RefObject,
  type SetStateAction,
} from "react";
import type {
  ApprovalRequest,
  BrowserSpaceState,
  ConversationTreeView,
  ErrorHotspot,
} from "@/core/bindings";
import type { ThreePartErrorView } from "@/core/errors";
import { ipc, isTauriRuntime } from "@/core/transport";
import {
  subscribeTransportResync,
  subscribeWebAuthRequired,
  type AuthRequiredNotice,
} from "@/core/transport/httpShell";

export interface FeedbackPrefill {
  title?: string;
  errorCode?: string | null;
  sourceFile?: string | null;
  sourceLine?: number | null;
  modulePath?: string | null;
  runId?: string | null;
  conversationId?: string | null;
  tags?: string[];
}

export interface UseWebSessionBridgeOptions {
  activeConvIdRef: RefObject<string | null>;
  activeRunIdRef: RefObject<string | null>;
  setTreeView: Dispatch<SetStateAction<ConversationTreeView | null>>;
  setPendingApprovals: Dispatch<SetStateAction<ApprovalRequest[]>>;
  setSpaces: Dispatch<SetStateAction<BrowserSpaceState[]>>;
  closeAllOverlays: () => void;
  openDiagnosticsForRun: (runId?: string | null) => Promise<void>;
  openFeedbackFromError: (prefill: FeedbackPrefill) => Promise<void>;
  openFeedbackInbox: () => Promise<void>;
}

export function useWebSessionBridge({
  activeConvIdRef,
  activeRunIdRef,
  setTreeView,
  setPendingApprovals,
  setSpaces,
  closeAllOverlays,
  openDiagnosticsForRun,
  openFeedbackFromError,
  openFeedbackInbox,
}: UseWebSessionBridgeOptions) {
  const [webAuthNotice, setWebAuthNotice] = useState<AuthRequiredNotice | null>(
    null,
  );
  const [bootstrapNonce, setBootstrapNonce] = useState(0);

  // Web shell auth-unlock & SSE reconnect / system:lagged state resynchronization
  useEffect(() => {
    if (isTauriRuntime()) return;
    const unsubAuth = subscribeWebAuthRequired((notice) => {
      setWebAuthNotice(notice);
    });
    const unsubResync = subscribeTransportResync(() => {
      const convId = activeConvIdRef.current;
      if (convId) {
        void ipc
          .getConversationTree(convId)
          .then((view) => setTreeView(view))
          .catch((err) => {
            console.warn(
              "[noexp/resync] failed to refresh conversation tree:",
              err,
            );
          });
      }
      void ipc
        .listPendingApprovals()
        .then((approvals) => setPendingApprovals(approvals))
        .catch((err) => {
          console.warn(
            "[noexp/resync] failed to refresh pending approvals:",
            err,
          );
        });
      void ipc
        .listBrowserSpaces()
        .then((spcs) => setSpaces(spcs))
        .catch((err) => {
          console.warn("[noexp/resync] failed to refresh browser spaces:", err);
        });
    });
    return () => {
      unsubAuth();
      unsubResync();
    };
  }, [activeConvIdRef, setPendingApprovals, setSpaces, setTreeView]);

  const handleWebAuthUnlocked = useCallback(() => {
    setWebAuthNotice(null);
    setBootstrapNonce((n) => n + 1);
  }, []);

  const handleReportErrorView = useCallback(
    (view: ThreePartErrorView) => {
      closeAllOverlays();
      void openFeedbackFromError({
        title: `[${view.code}]${view.sourceLocation ? ` (${view.sourceLocation})` : ""}`,
        errorCode: view.code,
        sourceFile: view.sourceFile,
        sourceLine: view.sourceLine,
        modulePath: view.modulePath,
        runId: view.runId,
        conversationId: activeConvIdRef.current,
      });
    },
    [activeConvIdRef, closeAllOverlays, openFeedbackFromError],
  );

  const handleReportFromDiagnostics = useCallback(
    (prefill: { runId?: string | null; errorCode?: string | null }) => {
      closeAllOverlays();
      void openFeedbackFromError({
        title: prefill.errorCode ? `[${prefill.errorCode}]` : "",
        errorCode: prefill.errorCode ?? null,
        runId: prefill.runId ?? activeRunIdRef.current,
        conversationId: activeConvIdRef.current,
      });
    },
    [activeConvIdRef, activeRunIdRef, closeAllOverlays, openFeedbackFromError],
  );

  const handleReportHotspot = useCallback(
    (hotspot: ErrorHotspot) => {
      closeAllOverlays();
      const loc = hotspot.sourceFile
        ? `${hotspot.sourceFile}${hotspot.sourceLine ? `:${hotspot.sourceLine}` : ""}`
        : (hotspot.modulePath ?? "");
      void openFeedbackFromError({
        title: `[${hotspot.errorCode}]${loc ? ` (${loc})` : ""}`,
        errorCode: hotspot.errorCode,
        sourceFile: hotspot.sourceFile ?? null,
        sourceLine: hotspot.sourceLine ?? null,
        modulePath: hotspot.modulePath ?? null,
        conversationId: activeConvIdRef.current,
        tags: ["hotspot"],
      });
    },
    [activeConvIdRef, closeAllOverlays, openFeedbackFromError],
  );

  const handleInspectHotspot = useCallback(
    (_hotspot: ErrorHotspot) => {
      closeAllOverlays();
      void openDiagnosticsForRun(null);
    },
    [closeAllOverlays, openDiagnosticsForRun],
  );

  const handleOpenFeedbackInbox = useCallback(() => {
    closeAllOverlays();
    void openFeedbackInbox();
  }, [closeAllOverlays, openFeedbackInbox]);

  return {
    webAuthNotice,
    bootstrapNonce,
    handleWebAuthUnlocked,
    handleReportErrorView,
    handleReportFromDiagnostics,
    handleReportHotspot,
    handleInspectHotspot,
    handleOpenFeedbackInbox,
  };
}

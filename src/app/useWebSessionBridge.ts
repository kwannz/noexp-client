import {
  useCallback,
  useEffect,
  useState,
  type Dispatch,
  type RefObject,
  type SetStateAction,
} from "react";
import type {
  AskRequest,
  BrowserSpaceState,
  ErrorHotspot,
} from "@/core/bindings";
import {
  buildFeedbackPrefill,
  parseAppError,
  type ThreePartErrorView,
  type ReportContext,
} from "@/core/errors";
import { useLayoutStore } from "@/core/layoutStore";
import { useRunStore } from "@/core/runStore";
import { ipc, isTauriRuntime } from "@/core/transport";
import {
  exchangeWebAccessCode,
  extractBootstrapTokenFromUrl,
  subscribeTransportResync,
  subscribeWebAuthRequired,
  type AuthRequiredNotice,
} from "@/core/transport/httpShell";
import { refreshOpenChatTree } from "@/app/refreshChatTree";
import { useChatStore } from "@/features/chat/store";
import { useDiagnosticsStore } from "@/features/diagnostics/store";
import { useFeedbackStore } from "@/features/feedback/store";
import { useWorkflowStore } from "@/features/workflows/store";
import { useWorkspaceStore } from "@/features/workspace/store";

export interface HashUnlockParams {
  href: string;
  replaceUrl?: (cleanedUrl: string) => void;
  exchangeCode?: (token: string) => Promise<string>;
  onUnlocked: () => void;
  onError: (notice: AuthRequiredNotice) => void;
}

/**
 * Handles secondary `#token=` / `#bootstrap_token=` unlocks triggered via `hashchange`
 * without requiring a full browser reload.
 */
export async function processHashUnlockUrl({
  href,
  replaceUrl,
  exchangeCode = exchangeWebAccessCode,
  onUnlocked,
  onError,
}: HashUnlockParams): Promise<boolean> {
  const { token, cleanedUrl } = extractBootstrapTokenFromUrl(href);
  if (!token) return false;
  if (cleanedUrl && replaceUrl) {
    replaceUrl(cleanedUrl);
  }
  try {
    await exchangeCode(token);
    onUnlocked();
    return true;
  } catch (err) {
    const parsed = parseAppError(err);
    onError({
      status: 401,
      code: parsed.code === "UI-001" ? "SRV-401" : parsed.code,
      reason: parsed.message,
    });
    return false;
  }
}

export interface UseWebSessionBridgeOptions {
  activeConvIdRef: RefObject<string | null>;
  setPendingApprovals: Dispatch<SetStateAction<AskRequest[]>>;
  setSpaces: Dispatch<SetStateAction<BrowserSpaceState[]>>;
}

export function useWebSessionBridge({
  activeConvIdRef,
  setPendingApprovals,
  setSpaces,
}: UseWebSessionBridgeOptions) {
  const [webAuthNotice, setWebAuthNotice] = useState<AuthRequiredNotice | null>(
    null,
  );
  const [bootstrapNonce, setBootstrapNonce] = useState(0);

  const reloadSession = useCallback(() => {
    setWebAuthNotice(null);
    setBootstrapNonce((n) => n + 1);
  }, []);

  // Web shell auth-unlock, secondary #token= hashchange unlock, & SSE reconnect / system:lagged resync
  useEffect(() => {
    if (isTauriRuntime()) return;
    const unsubAuth = subscribeWebAuthRequired((notice) => {
      setWebAuthNotice(notice);
    });
    const unsubResync = subscribeTransportResync(() => {
      const convId = activeConvIdRef.current;
      for (const id of Object.keys(useChatStore.getState().trees)) {
        void refreshOpenChatTree(id).catch((err) => {
          console.warn("[noexp/resync] failed to refresh conversation tree:", err);
        });
      }
      if (convId) {
        void useWorkflowStore
          .getState()
          .refreshWorkflow(convId)
          .catch((err) => {
            console.warn("[noexp/resync] failed to refresh workflow state:", err);
          });
        void useWorkspaceStore
          .getState()
          .refreshStatus(convId)
          .catch((err) => {
            console.warn("[noexp/resync] failed to refresh workspace status:", err);
          });
      }
      void useWorkflowStore
        .getState()
        .refreshBackgroundJobs()
        .catch((err) => {
          console.warn("[noexp/resync] failed to refresh background jobs:", err);
        });
      void ipc
        .listPendingAsks()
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

    const onHashChange = () => {
      if (typeof window === "undefined") return;
      void processHashUnlockUrl({
        href: window.location.href,
        replaceUrl: (cleaned) => {
          window.history.replaceState(null, "", cleaned);
        },
        onUnlocked: reloadSession,
        onError: (notice) => setWebAuthNotice(notice),
      });
    };
    window.addEventListener("hashchange", onHashChange);

    return () => {
      unsubAuth();
      unsubResync();
      window.removeEventListener("hashchange", onHashChange);
    };
  }, [
    activeConvIdRef,
    reloadSession,
    setPendingApprovals,
    setSpaces,
  ]);

  useEffect(() => {
    if (isTauriRuntime() || !webAuthNotice || typeof window === "undefined") {
      return;
    }
    void processHashUnlockUrl({
      href: window.location.href,
      replaceUrl: (cleaned) => {
        window.history.replaceState(null, "", cleaned);
      },
      onUnlocked: reloadSession,
      onError: (notice) => setWebAuthNotice(notice),
    });
  }, [reloadSession, webAuthNotice]);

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
    webAuthNotice,
    bootstrapNonce,
    reloadSession,
    handleReportErrorView,
    handleReportFromDiagnostics,
    handleReportHotspot,
    handleInspectHotspot,
    handleOpenFeedbackInbox,
  };
}

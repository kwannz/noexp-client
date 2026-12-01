import { useEffect, useRef, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";
import type {
  AskRequest,
  BrowserSpaceState,
  Conversation,
  ConversationTreeView,
  GlobalConfig,
  RunAttemptResetPayload,
  RunDeltaPayload,
  RunDonePayload,
  RunErrorPayload,
  RunPhasePayload,
  SshHostSummary,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import { isUserApprovalDecline } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import type { RunSequenceGap } from "@/core/runStore";
import { ipc } from "@/core/transport";
import { extractLatestPreviewableArtifact } from "@/core/markdown";
import { createAttemptRollbackTracker } from "@/app/attemptRollback";
import { createRunStreamCoordinator } from "@/app/runStreamBuffer";

const PREVIEW_AUTO_OPEN_MIN_WIDTH = 1024;

export function shouldAutoOpenPreviewSplit(viewportWidth?: number): boolean {
  const width =
    typeof viewportWidth === "number"
      ? viewportWidth
      : typeof window !== "undefined"
        ? window.innerWidth
        : PREVIEW_AUTO_OPEN_MIN_WIDTH;
  return width >= PREVIEW_AUTO_OPEN_MIN_WIDTH;
}

interface UseRunEventsParams {
  activeConvIdRef: MutableRefObject<string | null>;
  searchQueryRef: MutableRefObject<string>;
  treeViewRef?: MutableRefObject<ConversationTreeView | null>;
  setTreeView: Dispatch<SetStateAction<ConversationTreeView | null>>;
  setConfig: Dispatch<SetStateAction<GlobalConfig | null>>;
  setArtifact: Dispatch<SetStateAction<ArtifactPreview | null>>;
  setSplitTab: Dispatch<SetStateAction<"browser" | "preview" | "terminal" | "review">>;
  setSplitOpen: Dispatch<SetStateAction<boolean>>;
  setConversations: Dispatch<SetStateAction<Conversation[]>>;
  setPendingApprovals: Dispatch<SetStateAction<AskRequest[]>>;
  setSpaces: Dispatch<SetStateAction<BrowserSpaceState[]>>;
  setSshProfiles: Dispatch<SetStateAction<SshHostSummary[]>>;
  showToast: (
    text: string,
    kind?: "info" | "error",
    meta?: { err?: unknown; runId?: string | null },
  ) => void;
  approvalDeclinedText: string;
  onGroundingWarnings?: (messageId: string, warnings: string[]) => void;
  onRunFinishedForConv?: (conversationId: string) => void;
}

// Real-time IPC event subscriptions for runs, confirmations, browser sessions, and SSH
export function useRunEvents({
  activeConvIdRef,
  searchQueryRef,
  treeViewRef,
  setTreeView,
  setConfig,
  setArtifact,
  setSplitTab,
  setSplitOpen,
  setConversations,
  setPendingApprovals,
  setSpaces,
  setSshProfiles,
  showToast: showToastProp,
  approvalDeclinedText: approvalDeclinedTextProp,
  onGroundingWarnings,
  onRunFinishedForConv,
}: UseRunEventsParams) {
  const { t } = useI18n();
  const tRef = useRef(t);
  tRef.current = t;
  const attemptTrackerRef = useRef(createAttemptRollbackTracker());
  const showToastRef = useRef(showToastProp);
  showToastRef.current = showToastProp;
  const approvalDeclinedTextRef = useRef(approvalDeclinedTextProp);
  approvalDeclinedTextRef.current = approvalDeclinedTextProp;
  const onGroundingWarningsRef = useRef(onGroundingWarnings);
  onGroundingWarningsRef.current = onGroundingWarnings;
  const onRunFinishedForConvRef = useRef(onRunFinishedForConv);
  onRunFinishedForConvRef.current = onRunFinishedForConv;

  useEffect(() => {
    const unlisteners: UnlistenFn[] = [];
    let cancelled = false;
    const attemptTracker = attemptTrackerRef.current;
    const replayInFlight = new Set<string>();

    const openArtifactPreviewIfFound = (content: string, messageId: string) => {
      const found = extractLatestPreviewableArtifact(content, messageId);
      if (found) {
        setArtifact(found);
        setSplitTab("preview");
        // U-10: Do not forcibly cover chat on narrow viewports
        if (shouldAutoOpenPreviewSplit()) {
          setSplitOpen(true);
        }
      }
    };

    const resyncTreeForConversation = (conversationId: string, reason: string) => {
      if (activeConvIdRef.current !== conversationId) return;
      void ipc
        .getConversationTree(conversationId)
        .then(setTreeView)
        .catch((treeErr) => {
          console.warn(`[noexp/runStore] tree resync failed (${reason}):`, treeErr);
        });
    };

    let coordinatorRef: ReturnType<typeof createRunStreamCoordinator> | null = null;

    const handlePhaseEvent = (ev: RunPhasePayload) => {
      const applied = coordinatorRef?.handlePhase(ev);
      if (!applied?.applied) return;

      if (
        ev.phase === "cancelled" &&
        ev.detail &&
        /remote command may still be running|远端命令可能仍在运行/i.test(
          ev.detail,
        )
      ) {
        showToastRef.current(tRef.current("ssh.cancelledRemoteNotice"), "info");
      }

      if (ev.phase === "failed" || ev.phase === "cancelled") {
        resyncTreeForConversation(ev.conversationId, "failed/cancelled run");
      }
    };

    const handleDoneEvent = (ev: RunDonePayload) => {
      const done = coordinatorRef?.handleDone(ev);
      if (!done?.applied) return;

      if (typeof ev.balanceUsd === "number") {
        const nextBal = ev.balanceUsd;
        setConfig((c) => (c ? { ...c, balanceUsd: nextBal } : c));
      }

      onGroundingWarningsRef.current?.(
        ev.messageId,
        ev.groundingWarnings ?? [],
      );

      if (activeConvIdRef.current === ev.conversationId) {
        onRunFinishedForConvRef.current?.(ev.conversationId);
        if (done.mergedInPlace && done.finishedContent !== null) {
          openArtifactPreviewIfFound(done.finishedContent, ev.messageId);
        } else {
          void ipc
            .getConversationTree(ev.conversationId)
            .then((view) => {
              setTreeView(view);
              const finished = view.nodes[ev.messageId];
              if (finished) {
                openArtifactPreviewIfFound(finished.content, finished.id);
              }
            })
            .catch((err) => {
              console.warn(
                "[noexp/chat] failed to hydrate conversation tree on run:done:",
                err,
              );
            });
        }
      }

      // D-07: Preserve active sidebar search filter when refreshing conversation list
      const activeQuery = searchQueryRef.current.trim();
      void ipc
        .listConversations(activeQuery ? activeQuery : null)
        .then(setConversations)
        .catch((err) => {
          console.warn("[noexp/chat] failed to refresh conversation list:", err);
        });
    };

    const handleErrorEvent = (ev: RunErrorPayload) => {
      const applied = coordinatorRef?.handleError(ev);
      if (!applied?.applied) return;

      const showToast = showToastRef.current;
      const approvalDeclinedText = approvalDeclinedTextRef.current;
      const errText = ev.message || "Request failed";
      const isTerminal =
        typeof ev.terminal === "boolean"
          ? ev.terminal
          : !(typeof ev.retryAttempt === "number" && ev.retryAttempt > 0);
      // U-09: User-declined confirmation (strictly GRD-001) displays neutral notice instead of red error
      const declinedByUser = ev.errorCode
        ? isUserApprovalDecline(ev)
        : isUserApprovalDecline(errText);
      if (declinedByUser) {
        showToast(approvalDeclinedText, "info");
        return;
      }
      showToast(
        !isTerminal && ev.retryAttempt
          ? `Retrying (attempt ${ev.retryAttempt}): ${errText}`
          : errText,
        "error",
        { err: ev, runId: ev.runId },
      );
    };

    const dispatchReplayedEvent = (eventName: string, payload: unknown) => {
      if (!coordinatorRef) return;
      switch (eventName) {
        case "run:phase":
          handlePhaseEvent(payload as RunPhasePayload);
          break;
        case "run:reasoning":
          coordinatorRef.handleReasoning(payload as RunDeltaPayload);
          break;
        case "run:delta":
          coordinatorRef.handleDelta(payload as RunDeltaPayload);
          break;
        case "run:attempt_reset":
          coordinatorRef.handleAttemptReset(payload as RunAttemptResetPayload);
          break;
        case "run:done":
          handleDoneEvent(payload as RunDonePayload);
          break;
        case "run:error":
          handleErrorEvent(payload as RunErrorPayload);
          break;
        default:
          break;
      }
    };

    const handleSequenceGap = (gap: RunSequenceGap, conversationId: string) => {
      console.warn(
        `[noexp/runStore] Sequence gap detected for run ${gap.runId}: expected seq ${gap.expectedSeq}, received ${gap.receivedSeq}; requesting replay`,
      );
      if (replayInFlight.has(gap.runId)) return;
      replayInFlight.add(gap.runId);
      void ipc
        .replayEvents({ runId: gap.runId, sinceSeq: gap.expectedSeq - 1 })
        .then((batch) => {
          if (cancelled) return;
          if (batch.resyncRequired || batch.events.length === 0) {
            resyncTreeForConversation(conversationId, "sequence gap resync");
            return;
          }
          for (const item of batch.events) {
            dispatchReplayedEvent(item.event, item.payload);
          }
          coordinatorRef?.flushNow();
        })
        .catch((err) => {
          console.warn("[noexp/runStore] replay request failed, resyncing tree:", err);
          resyncTreeForConversation(conversationId, "replay request error");
        })
        .finally(() => {
          replayInFlight.delete(gap.runId);
        });
    };

    const coordinator = createRunStreamCoordinator({
      setTreeView,
      getCurrentTree: treeViewRef ? () => treeViewRef.current : undefined,
      onSequenceGap: handleSequenceGap,
      attemptTracker,
    });
    coordinatorRef = coordinator;

    const bind = async () => {
      const subs = await Promise.all([
        ipc.listen("run:phase", handlePhaseEvent),
        ipc.listen("run:attempt_reset", (ev) => {
          coordinator.handleAttemptReset(ev);
        }),
        ipc.listen("run:reasoning", (ev) => {
          coordinator.handleReasoning(ev);
        }),
        ipc.listen("run:delta", (ev) => {
          coordinator.handleDelta(ev);
        }),
        ipc.listen("run:done", handleDoneEvent),
        ipc.listen("run:error", handleErrorEvent),

        ipc.listen("ask:required", (req) => {
          setPendingApprovals((prev) => {
            if (prev.some((p) => p.requestId === req.requestId)) return prev;
            return [...prev, req];
          });
        }),

        ipc.listen("ask:resolved", (ev) => {
          setPendingApprovals((prev) =>
            prev.filter((p) => p.requestId !== ev.requestId),
          );
        }),

        ipc.listen("browser:space_updated", (sp) => {
          setSpaces((prev) => {
            const idx = prev.findIndex((x) => x.spaceId === sp.spaceId);
            if (idx === -1) return [...prev, sp];
            const copy = [...prev];
            copy[idx] = sp;
            return copy;
          });
        }),

        ipc.listen("ssh:status_updated", (prof) => {
          setSshProfiles((prev) => {
            const idx = prev.findIndex((p) => p.id === prof.id);
            if (idx === -1) return [...prev, prof];
            const copy = [...prev];
            copy[idx] = prof;
            return copy;
          });
        }),

        ipc.listen("conversation:title_updated", (ev) => {
          setConversations((prev) =>
            prev.map((c) =>
              c.id === ev.conversationId ? { ...c, title: ev.title } : c,
            ),
          );
          setTreeView((prev) =>
            prev && prev.conversation.id === ev.conversationId
              ? {
                  ...prev,
                  conversation: { ...prev.conversation, title: ev.title },
                }
              : prev,
          );
        }),
      ]);

      if (cancelled) {
        subs.forEach((u) => u());
      } else {
        unlisteners.push(...subs);
      }
    };

    void bind();

    return () => {
      cancelled = true;
      coordinator.dispose();
      unlisteners.forEach((u) => u());
    };
  }, [
    activeConvIdRef,
    searchQueryRef,
    treeViewRef,
    setArtifact,
    setConfig,
    setConversations,
    setPendingApprovals,
    setSpaces,
    setSplitOpen,
    setSplitTab,
    setSshProfiles,
    setTreeView,
  ]);
}

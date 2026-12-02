import type { SplitPaneTab } from "@/core/layoutModel";
import { useEffect, useRef, useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";
import type {
  AskRequest,
  BrowserSpaceState,
  GlobalConfig,
  RunAttemptResetPayload,
  RunDeltaPayload,
  RunDonePayload,
  RunErrorPayload,
  RunPhasePayload,
  RunUsagePayload,
} from "@/core/bindings";
import { isUserApprovalDecline, type ShowToast } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { getActiveRunIdForConversation, type RunSequenceGap } from "@/core/runStore";
import { ipc } from "@/core/transport";
import { extractLatestPreviewableArtifact } from "@/core/markdown";
import { createAttemptRollbackTracker } from "@/app/attemptRollback";
import { refreshOpenChatTree } from "@/app/refreshChatTree";
import { useConversationList } from "@/app/conversationList";
import { useChatStore } from "@/features/chat/store";
import { useSshStore } from "@/features/ssh/store";
import { useGroupStore } from "@/features/chat/groupStore";
import { createRunStreamCoordinator, type RunStreamCoordinatorOptions } from "@/app/runStreamBuffer";
import { logWarn } from "@/core/log";
import { useCompactionStore } from "@/core/compaction";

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
  autoPreviewOwnerRef: MutableRefObject<string | null>;
  setTreeView: RunStreamCoordinatorOptions["setTreeView"];
  setConfig: Dispatch<SetStateAction<GlobalConfig | null>>;
  setSplitTab: Dispatch<SetStateAction<SplitPaneTab>>;
  setSplitOpen: Dispatch<SetStateAction<boolean>>;
  setPendingApprovals: Dispatch<SetStateAction<AskRequest[]>>;
  setSpaces: Dispatch<SetStateAction<BrowserSpaceState[]>>;
  showToast: ShowToast;
  approvalDeclinedText: string;
  onGroundingWarnings?: (messageId: string, warnings: string[]) => void;
  onRunFinishedForConv?: (conversationId: string) => void;
}

// Real-time IPC event subscriptions for runs, confirmations, browser sessions, and SSH
export function useRunEvents({
  activeConvIdRef,
  autoPreviewOwnerRef,
  setTreeView,
  setConfig,
  setSplitTab,
  setSplitOpen,
  setPendingApprovals,
  setSpaces,
  showToast: showToastProp,
  approvalDeclinedText: approvalDeclinedTextProp,
  onGroundingWarnings,
  onRunFinishedForConv,
}: UseRunEventsParams) {
  const { t } = useI18n();
  const [usageByConversation, setUsageByConversation] = useState<Record<string, RunUsagePayload>>({});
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

    const openArtifactPreviewIfFound = (conversationId: string, content: string, messageId: string) => {
      if (activeConvIdRef.current !== conversationId || autoPreviewOwnerRef.current !== conversationId) return;
      if (!extractLatestPreviewableArtifact(content, messageId)) return;
      setSplitTab("preview");
      if (shouldAutoOpenPreviewSplit()) setSplitOpen(true);
    };

    const resyncTreeForConversation = (conversationId: string, reason: string) => {
      if (!useChatStore.getState().trees[conversationId]) return;
      void refreshOpenChatTree(conversationId)
        .catch((treeErr) => {
          logWarn("run-events", `tree_resync_failed (${reason})`, treeErr);
        });
    };

    let coordinatorRef: ReturnType<typeof createRunStreamCoordinator> | null = null;

    // Runs started by the backend (group members, queued messages) announce their reply
    // node only through events; load it once so the streamed text has a place to land.
    const hydratedMessages = new Set<string>();
    const handlePhaseEvent = (ev: RunPhasePayload) => {
      const applied = coordinatorRef?.handlePhase(ev);
      if (!applied?.applied) return;
      const openTree = useChatStore.getState().trees[ev.conversationId];
      if (openTree && ev.messageId && !openTree.nodes[ev.messageId] && !hydratedMessages.has(ev.messageId)) {
        hydratedMessages.add(ev.messageId);
        resyncTreeForConversation(ev.conversationId, "run started outside this view");
      }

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

    const handleUsageEvent = (ev: RunUsagePayload) => {
      if (!coordinatorRef?.handleUsage(ev).applied) return;
      setUsageByConversation((prev) => ({ ...prev, [ev.conversationId]: ev }));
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

      if (useChatStore.getState().trees[ev.conversationId]) {
        if (activeConvIdRef.current === ev.conversationId) onRunFinishedForConvRef.current?.(ev.conversationId);
        if (done.mergedInPlace && done.finishedContent !== null) {
          openArtifactPreviewIfFound(ev.conversationId, done.finishedContent, ev.messageId);
        } else {
          void refreshOpenChatTree(ev.conversationId)
            .then((view) => {
              if (!view || cancelled) return;
              const finished = view.nodes[ev.messageId];
              if (finished) {
                openArtifactPreviewIfFound(ev.conversationId, finished.content, finished.id);
              }
            })
            .catch((err) => {
              logWarn("run-events", "hydrate_tree_on_run_done_failed", err, ev.runId);
            });
        }
      }

      // D-07: the list owner keeps the active sidebar search on every refresh.
      void useConversationList.getState()
        .refresh()
        .catch((err) => {
          logWarn("run-events", "refresh_conversation_list_failed", err);
        });
    };

    const handleErrorEvent = (ev: RunErrorPayload) => {
      const applied = coordinatorRef?.handleError(ev);
      if (!applied?.applied) return;

      const showToast = showToastRef.current;
      const approvalDeclinedText = approvalDeclinedTextRef.current;
      const errText = ev.message || "Request failed";
      // U-09: User-declined confirmation (strictly GRD-001) displays neutral notice instead of red error
      const declinedByUser = ev.errorCode
        ? isUserApprovalDecline(ev)
        : isUserApprovalDecline(errText);
      if (declinedByUser) {
        showToast(approvalDeclinedText, "info");
        return;
      }
      showToast(ev, "error", { runId: ev.runId });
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
        case "run:usage":
          handleUsageEvent(payload as RunUsagePayload);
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
      logWarn(
        "run-events",
        "sequence_gap_detected",
        `Sequence gap detected for run ${gap.runId}: expected seq ${gap.expectedSeq}, received ${gap.receivedSeq}; requesting replay`,
        gap.runId,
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
          logWarn("run-events", "replay_request_failed_resyncing_tree", err, gap.runId);
          resyncTreeForConversation(conversationId, "replay request error");
        })
        .finally(() => {
          replayInFlight.delete(gap.runId);
        });
    };

    const coordinator = createRunStreamCoordinator({
      setTreeView,
      getCurrentTree: (id) => useChatStore.getState().trees[id] ?? null,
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
        ipc.listen("run:usage", handleUsageEvent),
        ipc.listen("run:done", handleDoneEvent),
        ipc.listen("run:error", handleErrorEvent),
        ipc.listen("compaction:start", (ev) => useCompactionStore.getState().start(ev)),
        ipc.listen("compaction:end", (ev) => {
          useCompactionStore.getState().end(ev);
          // Compacting by hand reports its own outcome where it was asked for; an automatic
          // compaction that succeeded says so here. Its failures already arrive as run notices.
          const runStreaming = !!ev.runId && getActiveRunIdForConversation(ev.conversationId) === ev.runId;
          // Stopping the compaction after a reply; stopping a running reply is reported by the run.
          if (ev.reason !== "manual" && ev.outcome === "cancelled" && !runStreaming) {
            showToastRef.current(tRef.current("toast.compactionCancelled"));
          }
          if (ev.reason !== "manual" && ev.outcome === "compacted") {
            // The tree's budget and segments change; a reply still streaming refreshes it when done.
            if (!runStreaming) resyncTreeForConversation(ev.conversationId, "compaction ended");
            showToastRef.current(
              ev.savedTokens != null
                ? tRef.current("toast.compactionAutoDone", { saved: ev.savedTokens.toLocaleString() })
                : tRef.current("toast.compactionAutoDoneUnknown"),
            );
          }
        }),
      ipc.listen("group:round", (round) => {
        useGroupStore.getState().finishRound(round);
        resyncTreeForConversation(round.conversationId, "group round finished");
      }),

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

        ipc.listen("ssh:status_updated", (prof) => useSshStore.getState().upsert(prof)),

        ipc.listen("conversation:title_updated", (ev) => {
          useConversationList.getState().patch(ev.conversationId, { title: ev.title });
          setTreeView((prev) =>
            prev && prev.conversation.id === ev.conversationId
              ? {
                  ...prev,
                  conversation: { ...prev.conversation, title: ev.title },
                }
              : prev, ev.conversationId,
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
    autoPreviewOwnerRef,
    setConfig,
    setPendingApprovals,
    setSpaces,
    setSplitOpen,
    setSplitTab,
      setTreeView,
  ]);
  return usageByConversation;
}

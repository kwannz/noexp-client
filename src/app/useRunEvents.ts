/**
 * 职责：实时订阅后端运行事件（phase/delta/usage/done/error）、压缩事件、群聊回合、审批、浏览器空间与 SSH 状态更新。
 * 边界与依赖：归属 `src/app/`，桥接 `@/core/transport` 事件总线、`./runStreamBuffer` 与各会话/资源 store。
 * 核心不变量/约束：序号缺口触发 `/api/events/replay` 并在越界时全量重同步会话树；零 `as` 断言派发重放事件。
 */
import { useEffect, useRef, useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";
import type {
  AskRequest,
  BrowserSpaceState,
  RunDonePayload,
  RunErrorPayload,
  RunEvent,
  RunPhasePayload,
  RunUsagePayload,
} from "@/core/bindings";
import { automaticCompactionEndEffects, useCompactionStore } from "@/core/compaction";
import { isUserApprovalDecline, type ShowToast } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import type { SplitPaneTab } from "@/core/layoutModel";
import { logWarn } from "@/core/log";
import { extractLatestPreviewableArtifact } from "@/core/markdown";
import { getActiveRunIdForConversation, type RunSequenceGap } from "@/core/runStore";
import { ipc } from "@/core/transport";
import { createAttemptRollbackTracker } from "@/app/attemptRollback";
import { useConversationList } from "@/app/conversationList";
import { refreshOpenChatTree } from "@/app/refreshChatTree";
import { createRunStreamCoordinator, type RunStreamCoordinatorOptions } from "@/app/runStreamBuffer";
import { useGroupStore } from "@/features/chat/groupStore";
import { useChatStore, useStreamingBufferStore } from "@/features/chat/store";
import { useSshStore } from "@/features/ssh/store";

const PREVIEW_AUTO_OPEN_MIN_WIDTH = 1024;

export function shouldAutoOpenPreviewSplit(viewportWidth?: number): boolean {
  const width = typeof viewportWidth === "number"
    ? viewportWidth
    : typeof window !== "undefined" ? window.innerWidth : PREVIEW_AUTO_OPEN_MIN_WIDTH;
  return width >= PREVIEW_AUTO_OPEN_MIN_WIDTH;
}

interface UseRunEventsParams {
  activeConvIdRef: MutableRefObject<string | null>;
  autoPreviewOwnerRef: MutableRefObject<string | null>;
  setTreeView: RunStreamCoordinatorOptions["setTreeView"];
  setSplitTab: Dispatch<SetStateAction<SplitPaneTab>>;
  setSplitOpen: Dispatch<SetStateAction<boolean>>;
  setPendingApprovals: Dispatch<SetStateAction<AskRequest[]>>;
  setSpaces: Dispatch<SetStateAction<BrowserSpaceState[]>>;
  showToast: ShowToast;
  approvalDeclinedText: string;
  onGroundingWarnings?: (messageId: string, warnings: string[]) => void;
  onRunFinishedForConv?: (conversationId: string) => void;
}

export function useRunEvents({
  activeConvIdRef, autoPreviewOwnerRef, setTreeView, setSplitTab, setSplitOpen,
  setPendingApprovals, setSpaces, showToast, approvalDeclinedText, onGroundingWarnings, onRunFinishedForConv,
}: UseRunEventsParams) {
  const { t } = useI18n();
  const [usageByConversation, setUsageByConversation] = useState<Record<string, RunUsagePayload>>({});
  const attemptTrackerRef = useRef(createAttemptRollbackTracker());
  const latest = useRef({ t, showToast, approvalDeclinedText, onGroundingWarnings, onRunFinishedForConv });
  latest.current = { t, showToast, approvalDeclinedText, onGroundingWarnings, onRunFinishedForConv };

  useEffect(() => {
    const unlisteners: UnlistenFn[] = [];
    let cancelled = false;
    const replayInFlight = new Set<string>();
    const hydratedMessages = new Set<string>();

    const openArtifactPreviewIfFound = (conversationId: string, content: string, messageId: string) => {
      if (activeConvIdRef.current !== conversationId || autoPreviewOwnerRef.current !== conversationId) return;
      if (!extractLatestPreviewableArtifact(content, messageId)) return;
      setSplitTab("preview");
      if (shouldAutoOpenPreviewSplit()) setSplitOpen(true);
    };

    const resyncTreeForConversation = (conversationId: string, reason: string) => {
      if (!useChatStore.getState().trees[conversationId]) return;
      void refreshOpenChatTree(conversationId).catch((err) => logWarn("run-events", `tree_resync_failed (${reason})`, err));
    };

    let coordinatorRef: ReturnType<typeof createRunStreamCoordinator> | null = null;

    const handlePhaseEvent = (ev: RunPhasePayload) => {
      if (!coordinatorRef?.handlePhase(ev).applied) return;
      const openTree = useChatStore.getState().trees[ev.conversationId];
      if (openTree && ev.messageId && !openTree.nodes[ev.messageId] && !hydratedMessages.has(ev.messageId)) {
        hydratedMessages.add(ev.messageId);
        const { conversationId, messageId } = ev;
        void refreshOpenChatTree(conversationId)
          .then((view) => { if (view && !cancelled) coordinatorRef?.adoptLoadedReply(conversationId, messageId); })
          .catch((err) => logWarn("run-events", "tree_resync_failed (run started outside this view)", err));
      }
      if (ev.phase === "cancelled" && ev.detail && /remote command may still be running|远端命令可能仍在运行/i.test(ev.detail)) {
        latest.current.showToast(latest.current.t("ssh.cancelledRemoteNotice"), "info");
      }
      if (ev.phase === "failed" || ev.phase === "cancelled") {
        resyncTreeForConversation(ev.conversationId, "failed/cancelled run");
      }
    };

    const handleUsageEvent = (ev: RunUsagePayload) => {
      if (coordinatorRef?.handleUsage(ev).applied) {
        setUsageByConversation((prev) => ({ ...prev, [ev.conversationId]: ev }));
      }
    };

    const handleDoneEvent = (ev: RunDonePayload) => {
      const done = coordinatorRef?.handleDone(ev);
      if (!done?.applied) return;
      useChatStore.getState().setTurnError(ev.conversationId, null);
      latest.current.onGroundingWarnings?.(ev.messageId, ev.groundingWarnings ?? []);

      if (useChatStore.getState().trees[ev.conversationId]) {
        if (activeConvIdRef.current === ev.conversationId) latest.current.onRunFinishedForConv?.(ev.conversationId);
        if (done.mergedInPlace && done.finishedContent !== null) {
          openArtifactPreviewIfFound(ev.conversationId, done.finishedContent, ev.messageId);
        }
        void refreshOpenChatTree(ev.conversationId)
          .then((view) => {
            const finished = !cancelled ? view?.nodes[ev.messageId] : undefined;
            if (finished) openArtifactPreviewIfFound(ev.conversationId, finished.content, finished.id);
          })
          .catch((err) => logWarn("run-events", "hydrate_tree_on_run_done_failed", err, ev.runId));
      }
      void useConversationList.getState().refresh().catch((err) => logWarn("run-events", "refresh_conversation_list_failed", err));
    };

    const handleErrorEvent = (ev: RunErrorPayload) => {
      if (!coordinatorRef?.handleError(ev).applied) return;
      const declined = ev.errorCode ? isUserApprovalDecline(ev) : isUserApprovalDecline(ev.message || "Request failed");
      if (declined) {
        latest.current.showToast(latest.current.approvalDeclinedText, "info");
      } else if (ev.terminal) {
        useChatStore.getState().setTurnError(ev.conversationId, ev);
        if (activeConvIdRef.current !== ev.conversationId) {
          latest.current.showToast(ev, "error", { runId: ev.runId });
        }
      } else {
        latest.current.showToast(ev, "error", { runId: ev.runId });
      }
    };

    const dispatchReplayedEvent = (item: RunEvent) => {
      if (!coordinatorRef) return;
      switch (item.event) {
        case "run:phase": handlePhaseEvent(item.payload); break;
        case "run:reasoning": coordinatorRef.handleReasoning(item.payload); break;
        case "run:delta": coordinatorRef.handleDelta(item.payload); break;
        case "run:attempt_reset": coordinatorRef.handleAttemptReset(item.payload); break;
        case "run:usage": handleUsageEvent(item.payload); break;
        case "run:done": handleDoneEvent(item.payload); break;
        case "run:error": handleErrorEvent(item.payload); break;
        default: break;
      }
    };

    const handleSequenceGap = (gap: RunSequenceGap, conversationId: string) => {
      logWarn(
        "run-events", "sequence_gap_detected",
        `Sequence gap detected for run ${gap.runId}: expected seq ${gap.expectedSeq}, received ${gap.receivedSeq}; requesting replay`,
        gap.runId,
      );
      if (replayInFlight.has(gap.runId)) return;
      replayInFlight.add(gap.runId);
      void ipc.replayEvents({ runId: gap.runId, sinceSeq: gap.expectedSeq - 1 })
        .then((batch) => {
          if (cancelled) return;
          if (batch.resyncRequired || batch.events.length === 0) {
            resyncTreeForConversation(conversationId, "sequence gap resync");
            return;
          }
          for (const item of batch.events) dispatchReplayedEvent(item);
          coordinatorRef?.flushNow();
        })
        .catch((err) => {
          logWarn("run-events", "replay_request_failed_resyncing_tree", err, gap.runId);
          resyncTreeForConversation(conversationId, "replay request error");
        })
        .finally(() => { replayInFlight.delete(gap.runId); });
    };

    const coordinator = createRunStreamCoordinator({
      setTreeView,
      getCurrentTree: (id) => useChatStore.getState().trees[id] ?? null,
      onSequenceGap: handleSequenceGap,
      attemptTracker: attemptTrackerRef.current,
    });
    coordinatorRef = coordinator;

    void Promise.all([
      ipc.listen("run:phase", handlePhaseEvent),
      ipc.listen("run:attempt_reset", (ev) => { coordinator.handleAttemptReset(ev); }),
      ipc.listen("run:reasoning", (ev) => { coordinator.handleReasoning(ev); }),
      ipc.listen("run:delta", (ev) => { coordinator.handleDelta(ev); }),
      ipc.listen("run:tool_execution", (ev) => { useStreamingBufferStore.getState().upsertToolExecution(ev); }),
      ipc.listen("run:usage", handleUsageEvent),
      ipc.listen("run:done", handleDoneEvent),
      ipc.listen("run:error", handleErrorEvent),
      ipc.listen("compaction:start", (ev) => useCompactionStore.getState().start(ev)),
      ipc.listen("compaction:end", (ev) => {
        useCompactionStore.getState().end(ev);
        const runStreaming = Boolean(ev.runId) && getActiveRunIdForConversation(ev.conversationId) === ev.runId;
        const { toast, resync } = automaticCompactionEndEffects(ev, runStreaming);
        if (resync) resyncTreeForConversation(ev.conversationId, "compaction ended");
        if (toast) latest.current.showToast(latest.current.t(toast.key, toast.params));
      }),
      ipc.listen("group:round", (round) => {
        useGroupStore.getState().finishRound(round);
        resyncTreeForConversation(round.conversationId, "group round finished");
      }),
      ipc.listen("ask:required", (req) => {
        setPendingApprovals((prev) => (prev.some((p) => p.requestId === req.requestId) ? prev : [...prev, req]));
      }),
      ipc.listen("ask:resolved", (ev) => {
        setPendingApprovals((prev) => prev.filter((p) => p.requestId !== ev.requestId));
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
        setTreeView((prev) => prev && prev.conversation.id === ev.conversationId
          ? { ...prev, conversation: { ...prev.conversation, title: ev.title } }
          : prev, ev.conversationId);
      }),
    ]).then((subs) => {
      if (cancelled) subs.forEach((u) => u());
      else unlisteners.push(...subs);
    });

    return () => {
      cancelled = true;
      coordinator.dispose();
      unlisteners.forEach((u) => u());
    };
  }, [activeConvIdRef, autoPreviewOwnerRef, setPendingApprovals, setSpaces, setSplitOpen, setSplitTab, setTreeView]);

  return usageByConversation;
}

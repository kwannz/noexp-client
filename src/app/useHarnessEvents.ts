import { useEffect, useRef, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";
import type {
  ApprovalRequest,
  BrowserSpaceState,
  Conversation,
  ConversationTreeView,
  GlobalConfig,
  SshHostSummary,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import type { SplitPaneTab } from "@/app/useCodeWorkspaceActions";
import { isUserApprovalDecline } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { useRunStore, type RunSequenceGap } from "@/core/runStore";
import { ipc } from "@/core/transport";
import { extractLatestPreviewableArtifact } from "@/core/markdown";
import { createAttemptRollbackTracker } from "@/app/attemptRollback";

export const PREVIEW_AUTO_OPEN_MIN_WIDTH = 1024;

export function shouldAutoOpenPreviewSplit(viewportWidth?: number): boolean {
  const width =
    typeof viewportWidth === "number"
      ? viewportWidth
      : typeof window !== "undefined"
        ? window.innerWidth
        : PREVIEW_AUTO_OPEN_MIN_WIDTH;
  return width >= PREVIEW_AUTO_OPEN_MIN_WIDTH;
}

interface UseHarnessEventsParams {
  activeConvIdRef: MutableRefObject<string | null>;
  searchQueryRef: MutableRefObject<string>;
  setTreeView: Dispatch<SetStateAction<ConversationTreeView | null>>;
  setConfig: Dispatch<SetStateAction<GlobalConfig | null>>;
  setArtifact: Dispatch<SetStateAction<ArtifactPreview | null>>;
  setSplitTab: Dispatch<SetStateAction<SplitPaneTab>>;
  setSplitOpen: Dispatch<SetStateAction<boolean>>;
  setConversations: Dispatch<SetStateAction<Conversation[]>>;
  setPendingApprovals: Dispatch<SetStateAction<ApprovalRequest[]>>;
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
export function useHarnessEvents({
  activeConvIdRef,
  searchQueryRef,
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
}: UseHarnessEventsParams) {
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

    const handleSequenceGap = (gap: RunSequenceGap, conversationId: string) => {
      console.warn(
        `[noexp/runStore] Sequence gap detected for run ${gap.runId}: expected seq ${gap.expectedSeq}, received ${gap.receivedSeq}; requesting replay`,
      );
      void ipc
        .replayEvents({ runId: gap.runId, sinceSeq: gap.expectedSeq - 1 })
        .then((batch) => {
          if (batch.resyncRequired && activeConvIdRef.current === conversationId) {
            return ipc.getConversationTree(conversationId).then(setTreeView);
          }
          return undefined;
        })
        .catch((err) => {
          console.warn("[noexp/runStore] replay request failed, resyncing tree:", err);
          if (activeConvIdRef.current === conversationId) {
            void ipc
              .getConversationTree(conversationId)
              .then(setTreeView)
              .catch((treeErr) => {
                console.warn("[noexp/runStore] tree resync failed:", treeErr);
              });
          }
        });
    };

    const bind = async () => {
      const subs = await Promise.all([
        ipc.listen("harness:phase", (ev) => {
          const applied = useRunStore.getState().onPhaseEvent(ev);
          if (applied.gap) {
            handleSequenceGap(applied.gap, ev.conversationId);
            return;
          }
          if (!applied.applied) return;

          if (
            (ev.phase === "executing_tool" || ev.phase === "awaiting_approval") &&
            ev.messageId
          ) {
            const targetId = ev.messageId;
            setTreeView((prev) => {
              if (!prev || prev.conversation.id !== ev.conversationId) {
                return prev;
              }
              const node = prev.nodes[targetId];
              if (node) {
                attemptTracker.checkpointCommitted(
                  targetId,
                  null,
                  node.content,
                  node.reasoning,
                );
              }
              return prev;
            });
          }

          if (
            ev.phase === "completed" ||
            ev.phase === "cancelled" ||
            ev.phase === "failed"
          ) {
            if (
              ev.phase === "cancelled" &&
              ev.detail &&
              /remote command may still be running|远端命令可能仍在运行/i.test(
                ev.detail,
              )
            ) {
              showToastRef.current(tRef.current("ssh.cancelledRemoteNotice"), "info");
            }
            if (ev.messageId) {
              attemptTracker.clear(ev.messageId);
            }
            if (ev.phase === "failed" || ev.phase === "cancelled") {
              if (ev.messageId) {
                const targetId = ev.messageId;
                setTreeView((prev) => {
                  if (!prev || prev.conversation.id !== ev.conversationId) {
                    return prev;
                  }
                  const target = prev.nodes[targetId];
                  if (
                    !target ||
                    target.role !== "assistant" ||
                    target.content.trim().length > 0 ||
                    (target.reasoning && target.reasoning.trim().length > 0)
                  ) {
                    return prev;
                  }
                  const nextNodes = { ...prev.nodes };
                  delete nextNodes[targetId];
                  if (target.parentId && nextNodes[target.parentId]) {
                    const parent = nextNodes[target.parentId];
                    const nextChildren = parent.childrenIds.filter(
                      (cid) => cid !== targetId,
                    );
                    nextNodes[target.parentId] = {
                      ...parent,
                      childrenIds: nextChildren,
                      activeChildId:
                        parent.activeChildId === targetId
                          ? (nextChildren[nextChildren.length - 1] ?? null)
                          : parent.activeChildId,
                    };
                  }
                  return {
                    ...prev,
                    nodes: nextNodes,
                    activePath: prev.activePath.filter((n) => n.id !== targetId),
                  };
                });
              }
              if (activeConvIdRef.current === ev.conversationId) {
                void ipc
                  .getConversationTree(ev.conversationId)
                  .then(setTreeView)
                  .catch((err) => {
                    console.warn(
                      "[noexp/chat] failed to refresh conversation tree after failed/cancelled run:",
                      err,
                    );
                  });
              }
            }
          }
        }),

        ipc.listen("harness:attempt_reset", (ev) => {
          setTreeView((prev) => {
            if (!prev || prev.conversation.id !== ev.conversationId) {
              return prev;
            }
            const node = prev.nodes[ev.messageId];
            if (!node) return prev;
            const rolled = attemptTracker.applyAttemptReset({
              messageId: ev.messageId,
              turn: ev.turn,
              attempt: ev.attempt,
              currentContent: node.content,
              currentReasoning: node.reasoning,
            });
            if (
              rolled.content === node.content &&
              rolled.reasoning === node.reasoning
            ) {
              return prev;
            }
            const resetNode = {
              ...node,
              content: rolled.content,
              reasoning: rolled.reasoning,
            };
            return {
              ...prev,
              nodes: { ...prev.nodes, [ev.messageId]: resetNode },
              activePath: prev.activePath.map((n) =>
                n.id === ev.messageId ? resetNode : n,
              ),
            };
          });
        }),

        ipc.listen("harness:reasoning", (ev) => {
          const applied = useRunStore.getState().onReasoningEvent(ev);
          if (applied.gap) {
            handleSequenceGap(applied.gap, ev.conversationId);
            return;
          }
          if (!applied.applied) return;

          setTreeView((prev) => {
            if (!prev || prev.conversation.id !== ev.conversationId) {
              return prev;
            }
            const target = prev.nodes[ev.messageId];
            if (!target) return prev;
            const updatedNode = {
              ...target,
              reasoning: (target.reasoning ?? "") + ev.delta,
            };
            return {
              ...prev,
              nodes: { ...prev.nodes, [ev.messageId]: updatedNode },
              activePath: prev.activePath.map((n) =>
                n.id === ev.messageId ? updatedNode : n,
              ),
            };
          });
        }),

        ipc.listen("harness:delta", (ev) => {
          const applied = useRunStore.getState().onDeltaEvent(ev);
          if (applied.gap) {
            handleSequenceGap(applied.gap, ev.conversationId);
            return;
          }
          if (!applied.applied) return;

          setTreeView((prev) => {
            if (!prev || prev.conversation.id !== ev.conversationId) {
              return prev;
            }
            const target = prev.nodes[ev.messageId];
            if (!target) return prev;
            const updatedNode = {
              ...target,
              content: target.content + ev.delta,
            };
            return {
              ...prev,
              nodes: { ...prev.nodes, [ev.messageId]: updatedNode },
              activePath: prev.activePath.map((n) =>
                n.id === ev.messageId ? updatedNode : n,
              ),
            };
          });
        }),

        ipc.listen("harness:done", (ev) => {
          const applied = useRunStore.getState().onDoneEvent(ev);
          if (applied.gap) {
            handleSequenceGap(applied.gap, ev.conversationId);
            return;
          }
          if (!applied.applied) return;

          attemptTracker.clear(ev.messageId);

          if (typeof ev.balanceUsd === "number") {
            const nextBal = ev.balanceUsd;
            setConfig((c) => (c ? { ...c, balanceUsd: nextBal } : c));
          }
          if (ev.budget || ev.usage || ev.reasoningDurationMs != null) {
            setTreeView((prev) => {
              if (!prev || prev.conversation.id !== ev.conversationId) {
                return prev;
              }
              const target = prev.nodes[ev.messageId];
              const updatedNode = target
                ? {
                    ...target,
                    tokenUsage: ev.usage ?? target.tokenUsage,
                    reasoningDurationMs:
                      ev.reasoningDurationMs ?? target.reasoningDurationMs,
                  }
                : undefined;
              return {
                ...prev,
                budget: ev.budget ?? prev.budget,
                nodes: updatedNode
                  ? { ...prev.nodes, [ev.messageId]: updatedNode }
                  : prev.nodes,
                activePath: updatedNode
                  ? prev.activePath.map((n) =>
                      n.id === ev.messageId ? updatedNode : n,
                    )
                  : prev.activePath,
              };
            });
          }
          onGroundingWarningsRef.current?.(
            ev.messageId,
            ev.groundingWarnings ?? [],
          );
          if (activeConvIdRef.current === ev.conversationId) {
            onRunFinishedForConvRef.current?.(ev.conversationId);
            void ipc.getConversationTree(ev.conversationId).then((view) => {
              setTreeView(view);
              const finished = view.nodes[ev.messageId];
              if (finished) {
                const found = extractLatestPreviewableArtifact(
                  finished.content,
                  finished.id,
                );
                if (found) {
                  setArtifact(found);
                  setSplitTab("preview");
                  // U-10: Do not forcibly cover chat on narrow viewports
                  if (shouldAutoOpenPreviewSplit()) {
                    setSplitOpen(true);
                  }
                }
              }
            });
          }
          // D-07: Preserve active sidebar search filter when refreshing conversation list
          const activeQuery = searchQueryRef.current.trim();
          void ipc
            .listConversations(activeQuery ? activeQuery : null)
            .then(setConversations);
        }),

        ipc.listen("harness:error", (ev) => {
          const applied = useRunStore.getState().onErrorEvent(ev);
          if (applied.gap) {
            handleSequenceGap(applied.gap, ev.conversationId);
            return;
          }
          if (!applied.applied) return;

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
        }),

        ipc.listen("hitl:approval_required", (req) => {
          setPendingApprovals((prev) => {
            if (prev.some((p) => p.requestId === req.requestId)) return prev;
            return [...prev, req];
          });
        }),

        ipc.listen("hitl:approval_resolved", (ev) => {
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
      attemptTracker.clearAll();
      unlisteners.forEach((u) => u());
    };
  }, [
    activeConvIdRef,
    searchQueryRef,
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

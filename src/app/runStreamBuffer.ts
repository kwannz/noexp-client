import type { SetStateAction } from "react";
import type {
  Attachment,
  Conversation,
  ConversationTreeView,
  MessageNode,
  RunAttemptResetPayload,
  RunDeltaPayload,
  RunDonePayload,
  RunErrorPayload,
  RunPhasePayload,
  RunUsagePayload,
  TokenBudget,
} from "@/core/bindings";
import {
  useRunStore,
  type RunEventApplyResult,
  type RunSequenceGap,
} from "@/core/runStore";
import {
  createAttemptRollbackTracker,
  type AttemptRollbackTracker,
} from "@/app/attemptRollback";

interface PendingDeltaEntry {
  conversationId: string;
  messageId: string;
  contentDelta: string;
  reasoningDelta: string;
}

export interface InsertSendPlaceholderParams {
  conversation: Conversation | null;
  conversationId: string;
  parentId: string | null;
  userMessageId: string | null;
  assistantMessageId: string;
  userContent: string;
  attachments: Attachment[];
  model: string;
  createdAt?: string;
}

export interface InsertRetryPlaceholderParams {
  conversationId: string;
  targetAssistantId: string;
  assistantMessageId: string;
  model: string;
  createdAt?: string;
}

export interface HandleDoneResult extends RunEventApplyResult {
  mergedInPlace: boolean;
  finishedContent: string | null;
}

export interface RunStreamCoordinatorOptions {
  setTreeView: (update: SetStateAction<ConversationTreeView | null>, conversationId: string) => void;
  getCurrentTree?: (conversationId: string) => ConversationTreeView | null;
  onSequenceGap: (gap: RunSequenceGap, conversationId: string) => void;
  attemptTracker?: AttemptRollbackTracker;
  scheduleFrame?: (cb: (ts: number) => void) => number;
  cancelFrame?: (id: number) => void;
}

function createInitialBudget(): TokenBudget {
  return {
    systemProtocolTokens: 0,
    globalRulesTokens: 0,
    skillTokens: 0,
    historyTokens: 0,
    mutedSavedTokens: 0,
    compactedSavedTokens: 0,
    activeCompactionsCount: 0,
    summaryTokens: 0,
    ragTokens: 0,
    storedOutputsCount: 0,
    totalContextTokens: 0,
    // Unknown until the server reports the published window: 0 renders as unavailable.
    contextWindow: 0,
    utilizationPct: 0,
    reportedContextTokens: null,
    trailingEstimateTokens: 0,
    windowIsEstimated: true,
    supersededCompactionIds: [],
  };
}

function prefixPathUpTo(
  activePath: MessageNode[],
  parentId: string | null,
): MessageNode[] {
  if (!parentId) return [];
  const idx = activePath.findIndex((n) => n.id === parentId);
  if (idx === -1) return activePath;
  return activePath.slice(0, idx + 1);
}

/**
 * Inserts the sent user node (if provided) and in-flight assistant placeholder
 * synchronously upon `send_message` acceptance (M13 #8), avoiding a blocking
 * `getConversationTree` round-trip so early `run:delta` packets are never dropped.
 */
export function insertSendPlaceholderNodes(
  prev: ConversationTreeView | null,
  params: InsertSendPlaceholderParams,
): ConversationTreeView | null {
  const {
    conversation,
    conversationId,
    parentId,
    userMessageId,
    assistantMessageId,
    userContent,
    attachments,
    model,
  } = params;
  const createdAt = params.createdAt ?? new Date().toISOString();

  let base: ConversationTreeView | null = prev;
  if (!base || base.conversation.id !== conversationId) {
    if (!conversation || conversation.id !== conversationId) {
      return prev;
    }
    base = {
      // A tree is only built here for a chat that has not loaded one yet: a new chat, with no saved draft.
      draft: { text: "", revision: 0 },
      conversation,
      nodes: {},
      activePath: [],
      budget: createInitialBudget(),
      interruptedRuns: [],
    };
  }

  if (base.nodes[assistantMessageId]) {
    return base;
  }

  const nextNodes: Record<string, MessageNode> = { ...base.nodes };
  const effectiveParentId =
    parentId && nextNodes[parentId]
      ? parentId
      : base.activePath.length > 0
        ? base.activePath[base.activePath.length - 1].id
        : null;
  const pathPrefix = prefixPathUpTo(base.activePath, effectiveParentId);
  const appended: MessageNode[] = [];

  let assistantParentId: string | null = effectiveParentId;
  let firstChildId = assistantMessageId;

  if (userMessageId) {
    const existingUser = nextNodes[userMessageId];
    const userNode: MessageNode = existingUser
      ? {
          ...existingUser,
          childrenIds: existingUser.childrenIds.includes(assistantMessageId)
            ? existingUser.childrenIds
            : [...existingUser.childrenIds, assistantMessageId],
          activeChildId: assistantMessageId,
        }
      : {
          id: userMessageId,
          conversationId,
          parentId: effectiveParentId,
          childrenIds: [assistantMessageId],
          activeChildId: assistantMessageId,
          role: "user",
          model: null,
          content: userContent,
          reasoning: null,
          reasoningDurationMs: null,
          mutedFromContext: false,
          tokenCount: 0,
          attachments,
          tokenUsage: null,
          createdAt,
        };
    nextNodes[userMessageId] = userNode;
    if (!existingUser) {
      appended.push(userNode);
    }
    assistantParentId = userMessageId;
    firstChildId = userMessageId;
  }

  if (effectiveParentId && nextNodes[effectiveParentId]) {
    const parentNode = nextNodes[effectiveParentId];
    const updatedParent: MessageNode = {
      ...parentNode,
      childrenIds: parentNode.childrenIds.includes(firstChildId)
        ? parentNode.childrenIds
        : [...parentNode.childrenIds, firstChildId],
      activeChildId: firstChildId,
    };
    nextNodes[effectiveParentId] = updatedParent;
    if (
      pathPrefix.length > 0 &&
      pathPrefix[pathPrefix.length - 1].id === effectiveParentId
    ) {
      pathPrefix[pathPrefix.length - 1] = updatedParent;
    }
  }

  const assistantNode: MessageNode = {
    id: assistantMessageId,
    conversationId,
    parentId: assistantParentId,
    childrenIds: [],
    activeChildId: null,
    role: "assistant",
    model: model || base.conversation.activeModel || null,
    content: "",
    reasoning: null,
    reasoningDurationMs: null,
    mutedFromContext: false,
    tokenCount: 0,
    attachments: [],
    tokenUsage: null,
    createdAt,
  };
  nextNodes[assistantMessageId] = assistantNode;
  appended.push(assistantNode);

  const rootMessageId =
    base.conversation.rootMessageId ??
    (effectiveParentId === null ? firstChildId : null);

  return {
    ...base,
    conversation: {
      ...base.conversation,
      activeModel: model || base.conversation.activeModel,
      rootMessageId,
      updatedAt: createdAt,
    },
    nodes: nextNodes,
    activePath: [...pathPrefix, ...appended],
  };
}

/**
 * Inserts a sibling assistant placeholder branch synchronously upon
 * `retry_message_with_model` acceptance (M13 #8).
 */
export function insertRetryPlaceholderNode(
  prev: ConversationTreeView | null,
  params: InsertRetryPlaceholderParams,
): ConversationTreeView | null {
  if (!prev || prev.conversation.id !== params.conversationId) {
    return prev;
  }
  if (prev.nodes[params.assistantMessageId]) {
    return prev;
  }
  const target = prev.nodes[params.targetAssistantId];
  if (!target) {
    return prev;
  }

  const createdAt = params.createdAt ?? new Date().toISOString();
  const nextNodes: Record<string, MessageNode> = { ...prev.nodes };
  const parentId = target.parentId;
  const pathPrefix = prefixPathUpTo(prev.activePath, parentId);

  if (parentId && nextNodes[parentId]) {
    const parentNode = nextNodes[parentId];
    const updatedParent: MessageNode = {
      ...parentNode,
      childrenIds: parentNode.childrenIds.includes(params.assistantMessageId)
        ? parentNode.childrenIds
        : [...parentNode.childrenIds, params.assistantMessageId],
      activeChildId: params.assistantMessageId,
    };
    nextNodes[parentId] = updatedParent;
    if (
      pathPrefix.length > 0 &&
      pathPrefix[pathPrefix.length - 1].id === parentId
    ) {
      pathPrefix[pathPrefix.length - 1] = updatedParent;
    }
  }

  const assistantNode: MessageNode = {
    id: params.assistantMessageId,
    conversationId: params.conversationId,
    parentId,
    childrenIds: [],
    activeChildId: null,
    role: "assistant",
    model: params.model,
    content: "",
    reasoning: null,
    reasoningDurationMs: null,
    mutedFromContext: false,
    tokenCount: 0,
    attachments: [],
    tokenUsage: null,
    createdAt,
  };
  nextNodes[params.assistantMessageId] = assistantNode;

  return {
    ...prev,
    conversation: {
      ...prev.conversation,
      activeModel: params.model,
      updatedAt: createdAt,
    },
    nodes: nextNodes,
    activePath: [...pathPrefix, assistantNode],
  };
}

function defaultScheduleFrame(cb: (ts: number) => void): number {
  if (typeof requestAnimationFrame === "function") {
    return requestAnimationFrame(cb);
  }
  return Number(setTimeout(() => cb(Date.now()), 16));
}

function defaultCancelFrame(id: number): void {
  if (typeof cancelAnimationFrame === "function") {
    cancelAnimationFrame(id);
    return;
  }
  clearTimeout(id);
}

/**
 * Coordinates rAF-coalesced delta/reasoning flushing, strict monotonic `seq` gap
 * detection, immediate pre-control flush, and incremental `run:done` tree merges (M13 #8-#9).
 */
export function createRunStreamCoordinator({
  setTreeView,
  getCurrentTree,
  onSequenceGap,
  attemptTracker = createAttemptRollbackTracker(),
  scheduleFrame = defaultScheduleFrame,
  cancelFrame = defaultCancelFrame,
}: RunStreamCoordinatorOptions) {
  const pendingByKey = new Map<string, PendingDeltaEntry>();
  const latestContentByMessage = new Map<string, string>();
  let rafId: number | null = null;

  const takePendingFor = (
    conversationId: string,
    messageId: string,
  ): PendingDeltaEntry | null => {
    const key = `${conversationId}\0${messageId}`;
    const entry = pendingByKey.get(key) ?? null;
    if (entry) {
      pendingByKey.delete(key);
    }
    return entry;
  };

  const flushNow = () => {
    if (rafId !== null) {
      cancelFrame(rafId);
      rafId = null;
    }
    if (pendingByKey.size === 0) {
      return;
    }
    const grouped = new Map<string, PendingDeltaEntry[]>();
    for (const entry of pendingByKey.values()) {
      const entries = grouped.get(entry.conversationId);
      if (entries) entries.push(entry);
      else grouped.set(entry.conversationId, [entry]);
    }
    pendingByKey.clear();
    for (const [conversationId, entries] of grouped) {
      setTreeView((prev) => {
        if (!prev) return prev;
        let nextNodes: Record<string, MessageNode> | null = null;
        const updatedById = new Map<string, MessageNode>();

        for (const entry of entries) {
          const target = (nextNodes ?? prev.nodes)[entry.messageId];
          if (!target) continue;
          if (!entry.contentDelta && !entry.reasoningDelta) continue;
          const updatedNode: MessageNode = {
            ...target,
            content: entry.contentDelta
              ? target.content + entry.contentDelta
              : target.content,
            reasoning: entry.reasoningDelta
              ? (target.reasoning ?? "") + entry.reasoningDelta
              : target.reasoning,
          };
          if (!nextNodes) {
            nextNodes = { ...prev.nodes };
          }
          nextNodes[entry.messageId] = updatedNode;
          updatedById.set(entry.messageId, updatedNode);
        }

        if (!nextNodes || updatedById.size === 0) {
          return prev;
        }

        return {
          ...prev,
          nodes: nextNodes,
          activePath: prev.activePath.map((n) => updatedById.get(n.id) ?? n),
        };
      }, conversationId);
    }
  };

  const enqueueDelta = (
    ev: RunDeltaPayload,
    kind: "content" | "reasoning",
  ) => {
    if (kind === "content") {
      latestContentByMessage.set(
        ev.messageId,
        (latestContentByMessage.get(ev.messageId) ?? "") + ev.delta,
      );
    }
    const key = `${ev.conversationId}\0${ev.messageId}`;
    const existing = pendingByKey.get(key);
    if (existing) {
      if (kind === "content") {
        existing.contentDelta += ev.delta;
      } else {
        existing.reasoningDelta += ev.delta;
      }
    } else {
      pendingByKey.set(key, {
        conversationId: ev.conversationId,
        messageId: ev.messageId,
        contentDelta: kind === "content" ? ev.delta : "",
        reasoningDelta: kind === "reasoning" ? ev.delta : "",
      });
    }
    if (rafId === null) {
      rafId = scheduleFrame(() => {
        rafId = null;
        flushNow();
      });
    }
  };

  const advanceStream = (ev: RunDeltaPayload | RunUsagePayload): RunEventApplyResult => {
    const applied = useRunStore.getState().onStreamEvent(ev);
    if (applied.gap) {
      flushNow();
      onSequenceGap(applied.gap, ev.conversationId);
    }
    return applied;
  };

  const handleDelta = (ev: RunDeltaPayload, kind: "content" | "reasoning" = "content") => {
    const result = advanceStream(ev);
    if (result.applied) enqueueDelta(ev, kind);
    return result;
  };

  const handlePhase = (ev: RunPhasePayload): RunEventApplyResult => {
    flushNow();
    const applied = useRunStore.getState().onPhaseEvent(ev);
    if (applied.gap) {
      onSequenceGap(applied.gap, ev.conversationId);
      return applied;
    }
    if (!applied.applied) return applied;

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
      }, ev.conversationId);
    }

    if (
      ev.phase === "completed" ||
      ev.phase === "cancelled" ||
      ev.phase === "failed"
    ) {
      if (ev.messageId) {
        attemptTracker.clear(ev.messageId);
        if (ev.phase !== "completed") {
          latestContentByMessage.delete(ev.messageId);
        }
      }
      if ((ev.phase === "failed" || ev.phase === "cancelled") && ev.messageId) {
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
        }, ev.conversationId);
      }
    }

    return applied;
  };

  const handleAttemptReset = (
    ev: RunAttemptResetPayload,
  ): RunEventApplyResult => {
    flushNow();
    const applied = useRunStore.getState().onAttemptResetEvent(ev);
    if (applied.gap) {
      onSequenceGap(applied.gap, ev.conversationId);
      return applied;
    }
    if (!applied.applied) return applied;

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
      latestContentByMessage.set(ev.messageId, rolled.content);
      return {
        ...prev,
        nodes: { ...prev.nodes, [ev.messageId]: resetNode },
        activePath: prev.activePath.map((n) =>
          n.id === ev.messageId ? resetNode : n,
        ),
      };
    }, ev.conversationId);

    return applied;
  };

  const handleDone = (ev: RunDonePayload): HandleDoneResult => {
    const applied = useRunStore.getState().onDoneEvent(ev);
    if (applied.gap) {
      flushNow();
      onSequenceGap(applied.gap, ev.conversationId);
      return { ...applied, mergedInPlace: false, finishedContent: null };
    }
    if (!applied.applied) {
      return { ...applied, mergedInPlace: false, finishedContent: null };
    }

    // Drain this message's buffered deltas so the final text + usage/budget/status
    // commit in a single atomic React state update (no double render on completion).
    const pendingForDone = takePendingFor(ev.conversationId, ev.messageId);
    flushNow();
    attemptTracker.clear(ev.messageId);

    const trackedContent = latestContentByMessage.get(ev.messageId) ?? null;
    latestContentByMessage.delete(ev.messageId);

    const snapshot = getCurrentTree?.(ev.conversationId) ?? null;
    const snapshotTarget =
      snapshot && snapshot.conversation.id === ev.conversationId
        ? snapshot.nodes[ev.messageId] ?? null
        : null;

    let mergedInPlace = Boolean(snapshotTarget);
    let finishedContent: string | null = snapshotTarget
      ? pendingForDone?.contentDelta
        ? snapshotTarget.content + pendingForDone.contentDelta
        : snapshotTarget.content
      : null;
    if (
      mergedInPlace &&
      trackedContent !== null &&
      (finishedContent === null || trackedContent.length > finishedContent.length)
    ) {
      finishedContent = trackedContent;
    }

    setTreeView((prev) => {
      if (!prev || prev.conversation.id !== ev.conversationId) {
        return prev;
      }
      const target = prev.nodes[ev.messageId];
      if (!target) {
        return prev;
      }
      const nextContent = pendingForDone?.contentDelta
        ? target.content + pendingForDone.contentDelta
        : target.content;
      const nextReasoning = pendingForDone?.reasoningDelta
        ? (target.reasoning ?? "") + pendingForDone.reasoningDelta
        : target.reasoning;
      if (!getCurrentTree) {
        mergedInPlace = true;
        finishedContent = nextContent;
      }
      const updatedNode: MessageNode = {
        ...target,
        content: nextContent,
        reasoning: nextReasoning,
        tokenUsage: ev.usage ?? target.tokenUsage,
        reasoningDurationMs:
          ev.reasoningDurationMs ?? target.reasoningDurationMs,
      };
      const nextInterrupted = prev.interruptedRuns.filter(
        (ir) => ir.runId !== ev.runId && ir.messageId !== ev.messageId,
      );
      return {
        ...prev,
        budget: ev.budget ?? prev.budget,
        interruptedRuns:
          nextInterrupted.length === prev.interruptedRuns.length
            ? prev.interruptedRuns
            : nextInterrupted,
        nodes: { ...prev.nodes, [ev.messageId]: updatedNode },
        activePath: prev.activePath.map((n) =>
          n.id === ev.messageId ? updatedNode : n,
        ),
      };
    }, ev.conversationId);

    return {
      ...applied,
      mergedInPlace,
      finishedContent,
    };
  };

  const handleError = (ev: RunErrorPayload): RunEventApplyResult => {
    flushNow();
    const applied = useRunStore.getState().onErrorEvent(ev);
    if (applied.gap) {
      onSequenceGap(applied.gap, ev.conversationId);
      return applied;
    }
    return applied;
  };

  /**
   * CREAO-12: a run started outside the composer (an approved plan, a queued message, a group
   * member) has no reply node until the open chat loads it from the server, mid-stream. Text this
   * window received before that was never applied, and the loaded node may already contain text
   * still buffered here. Call right after the load: the reply becomes whichever of the loaded text
   * and the received text contains the other, and the buffered text is not applied again.
   */
  const adoptLoadedReply = (conversationId: string, messageId: string) => {
    const received = latestContentByMessage.get(messageId);
    if (received === undefined) return;
    const pending = pendingByKey.get(`${conversationId}\0${messageId}`);
    setTreeView((prev) => {
      const node = prev?.conversation.id === conversationId ? prev.nodes[messageId] : undefined;
      if (!prev || !node) return prev;
      const content = received.startsWith(node.content)
        ? received
        : node.content.startsWith(received)
          ? node.content
          : null;
      if (content === null) return prev;
      if (pending) pending.contentDelta = "";
      if (content === node.content) return prev;
      const updated: MessageNode = { ...node, content };
      return {
        ...prev,
        nodes: { ...prev.nodes, [messageId]: updated },
        activePath: prev.activePath.map((n) => (n.id === messageId ? updated : n)),
      };
    }, conversationId);
  };

  const dispose = () => {
    if (rafId !== null) {
      cancelFrame(rafId);
      rafId = null;
    }
    pendingByKey.clear();
    latestContentByMessage.clear();
    attemptTracker.clearAll();
  };

  return {
    flushNow,
    handleDelta,
    handleReasoning: (ev: RunDeltaPayload) => handleDelta(ev, "reasoning"),
    handleUsage: advanceStream,
    handlePhase,
    handleAttemptReset,
    handleDone,
    handleError,
    adoptLoadedReply,
    dispose,
  };
}

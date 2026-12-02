import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle,
  ArrowDown,
  Box,
  Brain,
  ChevronDown,
  ChevronRight,
  Code2,
  GitBranch,
  KeyRound,
  Layers,
  RotateCcw,
  Sparkles,
  X,
} from "lucide-react";
import type {
  RunPhase,
  InterruptedRunInfo,
  MemoryEntry,
  MessageNode,
  Skill,
} from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { ipc } from "@/core/transport";
import { Badge, Button } from "@/ui/primitives";
import { ChatMessageItem } from "@/features/chat/ChatMessageItem";
import { DelegateCard } from "@/features/chat/DelegateCard";
import {
  extractDelegateCardsFromContent,
  extractDelegateCardsFromTraceEvents,
  type ParsedDelegateResult,
} from "@/features/chat/delegateEvidence";
import {
  buildContinueInterruptedPrompt,
  indexInterruptedRunsByMessage,
} from "@/features/chat/interruptedRun";
import {
  selectChatDraft, resolveQuickPromptClick,
  useChatStore,
} from "@/features/chat/store";
import {
  computeItemScrollOffset,
  computeVirtualWindow,
  DEFAULT_MESSAGE_GAP_PX,
  DEFAULT_OVERSCAN_ITEMS,
  estimateMessageHeight,
} from "@/features/chat/virtualList";
import { createAutoFollowScrollController } from "@/features/chat/autoFollowScroll";
import { useGroupStore } from "@/features/chat/groupStore";

interface ChatStreamProps {
  emptyView: "examples" | "main" | "side" | null;
  conversationId: string | null;
  activePath: MessageNode[];
  nodes: Record<string, MessageNode>;
  activePreset: Skill | null;
  streamingMessageId: string | null;
  harnessPhase: RunPhase;
  hasApiKey: boolean;
  gatewayLabel?: string;
  scrollSignal: number;
  onOpenSettings: () => void;
  onSwitchBranch: (parentId: string, childId: string) => void;
  onRetryWithModel: (assistantMessageId: string) => void;
  onForkFromMessage?: (messageId: string) => void;
  onReturnToParent?: (text: string) => void;
  contextEndMessageId?: string | null;
  onToggleMute: (messageId: string, muted: boolean) => void;
  onPreviewArtifact: (artifact: ArtifactPreview) => void;
  onQuickPrompt: (prompt: string) => void;
  interruptedRuns?: InterruptedRunInfo[];
  onContinueInterruptedRun?: (prompt: string) => void;
  groundingWarningsByMessage?: Record<string, string[]>;
  workflowPlanSlot?: ReactNode;
}

const STARTER_CARDS: Array<{
  icon: typeof Box; badgeKey: TranslationKey; titleKey: TranslationKey; promptKey: TranslationKey;
}> = [
  { icon: Box, badgeKey: "starter.shenron.badge", titleKey: "starter.shenron.title", promptKey: "starter.shenron.prompt" },
  { icon: Sparkles, badgeKey: "starter.dashboard.badge", titleKey: "starter.dashboard.title", promptKey: "starter.dashboard.prompt" },
  { icon: Code2, badgeKey: "starter.react.badge", titleKey: "starter.react.title", promptKey: "starter.react.prompt" },
  { icon: Layers, badgeKey: "starter.svg.badge", titleKey: "starter.svg.title", promptKey: "starter.svg.prompt" },
];

export function ChatStream({
  emptyView,
  conversationId,
  activePath,
  nodes,
  activePreset,
  streamingMessageId,
  harnessPhase,
  hasApiKey,
  gatewayLabel,
  scrollSignal,
  onOpenSettings,
  onSwitchBranch,
  onRetryWithModel,
  onForkFromMessage,
  onReturnToParent,
  contextEndMessageId,
  onToggleMute,
  onPreviewArtifact,
  onQuickPrompt,
  interruptedRuns,
  onContinueInterruptedRun,
  groundingWarningsByMessage,
  workflowPlanSlot,
}: ChatStreamProps) {
  const { t, locale } = useI18n();
  const groupBots = useGroupStore((state) => (conversationId ? state.groups[conversationId]?.bots : undefined));
  const tr = t;
  const { referenceIds, referenceEnd } = useMemo(() => {
    const referenceIds = new Set<string>();
    let node = contextEndMessageId ? nodes[contextEndMessageId] : undefined;
    while (node && !referenceIds.has(node.id)) {
      referenceIds.add(node.id);
      node = node.parentId ? nodes[node.parentId] : undefined;
    }
    const last = activePath.reduce<string | null>((end, message) => referenceIds.has(message.id) ? message.id : end, null);
    return { referenceIds, referenceEnd: last };
  }, [activePath, contextEndMessageId, nodes]);
  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const bottomRef = useRef<HTMLDivElement>(null);
  const [autoFollow, setAutoFollow] = useState(true);
  const [rememberedEntries, setRememberedEntries] = useState<MemoryEntry[]>([]);
  const [undoingMemoryId, setUndoingMemoryId] = useState<string | null>(null);
  const [undoMemoryError, setUndoMemoryError] = useState<string | null>(null);
  const [traceDelegateCards, setTraceDelegateCards] = useState<
    ParsedDelegateResult[]
  >([]);
  const [delegatesExpanded, setDelegatesExpanded] = useState(true);
  const [highlightedMessageId, setHighlightedMessageId] = useState<
    string | null
  >(null);
  const highlightTimerRef = useRef<number | null>(null);
  const locateRafRef = useRef<number | null>(null);
  const [pendingStarter, setPendingStarter] = useState<{
    title: string;
    prompt: string;
  } | null>(null);
  const [branchDirByParent, setBranchDirByParent] = useState<
    Record<string, -1 | 1>
  >({});

  // Virtualized scroll metrics & measured item heights (C-04 / M13 #11)
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(720);
  const measuredHeightsRef = useRef<Map<string, number>>(new Map());
  const [measureVersion, setMeasureVersion] = useState(0);
  const streamingMessageIdRef = useRef<string | null>(streamingMessageId);
  streamingMessageIdRef.current = streamingMessageId;
  const scrollControllerRef = useRef<ReturnType<
    typeof createAutoFollowScrollController
  > | null>(null);
  if (scrollControllerRef.current === null) {
    scrollControllerRef.current = createAutoFollowScrollController({
      onAutoFollowChange: setAutoFollow,
      onScrollTopChange: setScrollTop,
    });
  }

  // Keep latest prop callbacks in refs so memoized ChatMessageItem rows never bust on parent re-renders
  const callbacksRef = useRef({
    onSwitchBranch,
    onRetryWithModel,
    onForkFromMessage,
    onToggleMute,
    onPreviewArtifact,
    onContinueInterruptedRun,
  });
  callbacksRef.current = {
    onSwitchBranch,
    onRetryWithModel,
    onForkFromMessage,
    onToggleMute,
    onPreviewArtifact,
    onContinueInterruptedRun,
  };

  const interruptedByMessage = useMemo(
    () => indexInterruptedRunsByMessage(interruptedRuns),
    [interruptedRuns],
  );

  const handleContinueInterruptedRun = useCallback(
    (info: InterruptedRunInfo) => {
      callbacksRef.current.onContinueInterruptedRun?.(
        buildContinueInterruptedPrompt(info, locale),
      );
    },
    [locale],
  );

  const handleSwitchBranch = useCallback(
    (parentId: string, childId: string, dir: -1 | 1) => {
      setBranchDirByParent((prev) => ({ ...prev, [parentId]: dir }));
      callbacksRef.current.onSwitchBranch(parentId, childId);
    },
    [],
  );

  const handleRetryWithModel = useCallback(
    (assistantMessageId: string) => {
      callbacksRef.current.onRetryWithModel(assistantMessageId);
    },
    [],
  );

  const handleForkFromMessage = useCallback((messageId: string) => {
    callbacksRef.current.onForkFromMessage?.(messageId);
  }, []);

  const handleToggleMute = useCallback((messageId: string, muted: boolean) => {
    callbacksRef.current.onToggleMute(messageId, muted);
  }, []);

  const handlePreviewArtifact = useCallback((artifact: ArtifactPreview) => {
    callbacksRef.current.onPreviewArtifact(artifact);
  }, []);

  const handleMeasureHeight = useCallback((messageId: string, height: number) => {
    const prev = measuredHeightsRef.current.get(messageId);
    if (prev !== undefined && Math.abs(prev - height) < 2) {
      return;
    }
    measuredHeightsRef.current.set(messageId, height);
    // M13 #11: While actively streaming & sticky at bottom, keep DOM pinned via ref
    // without triggering an extra measureVersion React re-render on every growing line.
    if (
      messageId === streamingMessageIdRef.current &&
      scrollControllerRef.current?.isAutoFollowing()
    ) {
      scrollControllerRef.current.followIfActive(scrollContainerRef.current);
      return;
    }
    setMeasureVersion((v) => v + 1);
  }, []);

  const handleStarterCardClick = (card: { title: string; prompt: string }) => {
    const currentDraft = selectChatDraft(useChatStore.getState(), conversationId).text;
    if (resolveQuickPromptClick({ currentDraft }) === "confirm-with-draft") {
      setPendingStarter(card);
      return;
    }
    setPendingStarter(null);
    onQuickPrompt(card.prompt);
  };

  const confirmPendingStarter = () => {
    if (!pendingStarter) return;
    const currentDraft = selectChatDraft(useChatStore.getState(), conversationId).text;
    if (!hasApiKey && currentDraft.trim().length > 0) {
      useChatStore.getState().updateDraft(conversationId, { stashedDraft: currentDraft });
    }
    const promptToRun = pendingStarter.prompt;
    setPendingStarter(null);
    onQuickPrompt(promptToRun);
  };

  useEffect(() => {
    measuredHeightsRef.current.clear();
    scrollControllerRef.current?.resetForConversation();
    setScrollTop(0);
    setRememberedEntries([]);
    setUndoMemoryError(null);
    setTraceDelegateCards([]);
    setHighlightedMessageId(null);
  }, [conversationId]);

  // Load delegated sub-run summaries from run_trace for this conversation (6.3)
  useEffect(() => {
    if (!conversationId || streamingMessageId) return;
    let active = true;
    void ipc
      .getRunTrace({ conversationId, limit: 200 })
      .then((events) => {
        if (!active) return;
        setTraceDelegateCards(extractDelegateCardsFromTraceEvents(events));
      })
      .catch((err) => {
        console.warn("[chat] failed to load delegated sub-run trace:", err);
      });
    return () => {
      active = false;
    };
  }, [conversationId, streamingMessageId, activePath.length]);

  const locatableMessageIds = useMemo(
    () => new Set(activePath.map((m) => m.id)),
    [activePath],
  );

  const inlineDelegateRunIds = useMemo(() => {
    const ids = new Set<string>();
    if (traceDelegateCards.length === 0) return ids;
    for (const msg of activePath) {
      if (msg.role === "user" || msg.id === streamingMessageId) continue;
      const { cards } = extractDelegateCardsFromContent(msg.content, msg.id);
      for (const c of cards) {
        if (c.runId) ids.add(c.runId);
      }
    }
    return ids;
  }, [activePath, streamingMessageId, traceDelegateCards.length]);

  const visibleTraceDelegates = useMemo(
    () =>
      traceDelegateCards.filter(
        (card) => !card.runId || !inlineDelegateRunIds.has(card.runId),
      ),
    [traceDelegateCards, inlineDelegateRunIds],
  );

  useEffect(() => {
    return () => {
      if (highlightTimerRef.current !== null) {
        window.clearTimeout(highlightTimerRef.current);
      }
      if (locateRafRef.current !== null) {
        window.cancelAnimationFrame(locateRafRef.current);
      }
    };
  }, []);

  const itemIds = useMemo(() => activePath.map((m) => m.id), [activePath]);
  const estimatedHeights = useMemo(
    () => activePath.map((m) => estimateMessageHeight(m)),
    [activePath],
  );

  const handleLocateMessage = useCallback(
    (targetMessageId: string) => {
      setHighlightedMessageId(targetMessageId);

      if (highlightTimerRef.current !== null) {
        window.clearTimeout(highlightTimerRef.current);
      }
      if (locateRafRef.current !== null) {
        window.cancelAnimationFrame(locateRafRef.current);
        locateRafRef.current = null;
      }

      const selector = `[data-message-id="${targetMessageId.replace(/"/g, '\\"')}"]`;
      const container = scrollContainerRef.current;
      if (container) {
        const targetEl = container.querySelector<HTMLElement>(selector);
        if (targetEl) {
          scrollControllerRef.current?.pauseForLocate(container.scrollTop, null);
          targetEl.scrollIntoView({ behavior: "smooth", block: "center" });
        } else {
          const targetIdx = itemIds.indexOf(targetMessageId);
          if (targetIdx >= 0) {
            const offset = computeItemScrollOffset({
              itemIds,
              estimatedHeights,
              measuredHeights: measuredHeightsRef.current,
              targetIndex: targetIdx,
              gapPx: DEFAULT_MESSAGE_GAP_PX,
            });
            scrollControllerRef.current?.pauseForLocate(offset, container);
            locateRafRef.current = window.requestAnimationFrame(() => {
              locateRafRef.current = null;
              const mountedEl =
                scrollContainerRef.current?.querySelector<HTMLElement>(
                  selector,
                );
              mountedEl?.scrollIntoView({
                behavior: "smooth",
                block: "center",
              });
            });
          }
        }
      } else {
        scrollControllerRef.current?.pauseForLocate(0, null);
      }

      highlightTimerRef.current = window.setTimeout(() => {
        highlightTimerRef.current = null;
        setHighlightedMessageId((curr) =>
          curr === targetMessageId ? null : curr,
        );
      }, 2000);
    },
    [itemIds, estimatedHeights],
  );

  // Listen for memory:remembered events to display "Remembered + 1-click Undo" banner (6.6)
  useEffect(() => {
    if (!conversationId) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    void ipc
      .listen("memory:remembered", (payload) => {
        if (!active || payload.conversationId !== conversationId) return;
        setRememberedEntries((prev) =>
          prev.some((e) => e.id === payload.entry.id)
            ? prev
            : [...prev, payload.entry],
        );
      })
      .then((fn) => {
        if (!active) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch((err) => {
        console.warn("[chat] failed to subscribe to memory:remembered:", err);
      });
    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, [conversationId]);

  const handleUndoRemembered = useCallback(async (entry: MemoryEntry) => {
    setUndoingMemoryId(entry.id);
    setUndoMemoryError(null);
    try {
      await ipc.deleteMemory({ palaceId: entry.palaceId, entryId: entry.id });
      setRememberedEntries((prev) => prev.filter((e) => e.id !== entry.id));
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setUndoMemoryError(msg);
      console.warn("[chat] failed to undo remembered memory entry:", err);
    } finally {
      setUndoingMemoryId((curr) => (curr === entry.id ? null : curr));
    }
  }, []);

  useEffect(() => {
    scrollControllerRef.current?.jumpToLatest(scrollContainerRef.current);
  }, [scrollSignal]);

  // Track viewport container height via ResizeObserver
  useEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    const updateHeight = () => {
      if (el.clientHeight > 0) {
        setViewportHeight(el.clientHeight);
      }
    };
    updateHeight();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(updateHeight);
    observer.observe(el);
    return () => observer.disconnect();
  }, [activePath.length === 0]);

  const pinnedIndex = useMemo(() => {
    const pinnedMsgId = highlightedMessageId;
    if (!pinnedMsgId) return null;
    const idx = itemIds.indexOf(pinnedMsgId);
    return idx >= 0 ? idx : null;
  }, [itemIds, highlightedMessageId]);

  const virtualWindow = useMemo(
    () =>
      computeVirtualWindow({
        itemIds,
        estimatedHeights,
        measuredHeights: measuredHeightsRef.current,
        scrollTop,
        viewportHeight,
        overscan: DEFAULT_OVERSCAN_ITEMS,
        gapPx: DEFAULT_MESSAGE_GAP_PX,
        stickyBottom: autoFollow,
        pinnedIndex,
      }),
    [
      itemIds,
      estimatedHeights,
      measureVersion,
      scrollTop,
      viewportHeight,
      autoFollow,
      pinnedIndex,
    ],
  );

  const streamSignature = useMemo(() => {
    const last = activePath[activePath.length - 1];
    if (!last) return "0";
    return `${activePath.length}:${last.id}:${last.content.length}:${last.reasoning?.length ?? 0}`;
  }, [activePath]);

  const handleScroll = useCallback(() => {
    scrollControllerRef.current?.handleScroll(scrollContainerRef.current);
  }, []);

  useEffect(() => {
    const controller = scrollControllerRef.current;
    if (!controller?.isAutoFollowing()) return;
    const el = scrollContainerRef.current;
    if (el) {
      controller.followIfActive(el);
    } else {
      bottomRef.current?.scrollIntoView({
        behavior: streamingMessageId ? "auto" : "smooth",
        block: "end",
      });
    }
  }, [streamSignature, streamingMessageId, autoFollow, measureVersion]);

  if (activePath.length === 0 && emptyView === "examples") {
    return (
      <div className="flex-1 overflow-y-auto px-5 sm:px-8 py-10 flex items-center justify-center">
        <div className="w-full max-w-[700px] text-center space-y-6 animate-surface-enter">
          {/* Status / Preset Pill (U-04: never show duplicate pulsing CTA when disconnected) */}
          {(activePreset || hasApiKey) && (
            <div className="flex flex-wrap items-center justify-center gap-2">
              {activePreset && (
                <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-surface border border-hairline text-[12px] text-ink-secondary shadow-sm">
                  <Sparkles className="h-3.5 w-3.5 text-accent-warm" />
                  <span>
                    {t("chat.skillBadge", { title: activePreset.title })}
                  </span>
                </div>
              )}
              {hasApiKey && (
                <button
                  type="button"
                  onClick={onOpenSettings}
                  className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-surface hover:bg-elevated border border-hairline text-[12px] text-ink-secondary transition-colors shadow-sm"
                >
                  <span className="h-2 w-2 rounded-full bg-accent-emerald" />
                  <span>
                    {t("chat.gatewayBadge", {
                      label: gatewayLabel || t("chat.connected"),
                    })}
                  </span>
                </button>
              )}
            </div>
          )}

          {/* Editorial Hero Title */}
          <div className="space-y-2.5">
            <h1 className="text-[28px] sm:text-[34px] font-semibold tracking-tight text-ink-primary leading-[1.15]">
              {t("chat.heroTitle")}
            </h1>
            <p className="text-[14px] text-ink-secondary max-w-[520px] mx-auto leading-relaxed">
              {t("chat.heroDescBeforeStudio")}
              <span className="font-medium text-ink-primary">
                {t("studio.title")}
              </span>
              {t("chat.heroDescBetween")}
              <span className="font-mono text-accent-warm">@</span>
              {t("chat.heroDescAfterAt")}
            </p>
          </div>

          {!hasApiKey && (
            <div className="mx-auto max-w-[480px] flex items-center justify-between gap-3 rounded-2xl bg-surface border border-accent-warm/35 px-4 py-3 text-left shadow-sm">
              <div className="flex items-center gap-2.5 min-w-0">
                <div className="h-8 w-8 rounded-xl bg-[var(--accent-warm-soft)] flex items-center justify-center shrink-0">
                  <KeyRound className="h-4 w-4 text-accent-warm" />
                </div>
                <div className="min-w-0">
                  <div className="text-[12.5px] font-semibold text-ink-primary truncate">
                    {t("chat.configureGatewayTitle")}
                  </div>
                  <div className="text-[11.5px] text-ink-muted truncate">
                    {t("chat.configureGatewaySubtitle")}
                  </div>
                </div>
              </div>
              <Button
                variant="accent"
                size="sm"
                className="shrink-0 whitespace-nowrap"
                onClick={onOpenSettings}
              >
                {t("common.connect")}
              </Button>
            </div>
          )}

          {pendingStarter && (
            <div
              role="status"
              className="mx-auto max-w-[560px] flex flex-wrap items-center justify-between gap-2.5 rounded-2xl bg-surface border border-accent-warm/45 px-4 py-2.5 text-left shadow-sm animate-surface-enter"
            >
              <div className="text-[12px] text-ink-primary min-w-0">
                <span className="font-medium">
                  {t("chat.unsentDraftNotice")}
                </span>{" "}
                <span className="text-ink-secondary">
                  {hasApiKey
                    ? t("chat.sendStarterConfirm", {
                        title: pendingStarter.title,
                      })
                    : t("chat.loadStarterConfirm", {
                        title: pendingStarter.title,
                      })}
                </span>
              </div>
              <div className="flex items-center gap-1.5 shrink-0">
                <Button
                  variant="accent"
                  size="xs"
                  onClick={confirmPendingStarter}
                >
                  {hasApiKey
                    ? t("chat.sendStarterKeepDraft")
                    : t("chat.useStarter")}
                </Button>
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={() => setPendingStarter(null)}
                >
                  {t("common.cancel")}
                </Button>
              </div>
            </div>
          )}

          {/* 2x2 Curated Showcase Cards */}
          <div className="grid grid-cols-[repeat(auto-fit,minmax(230px,1fr))] gap-3 pt-1 text-left">
            {STARTER_CARDS.map((card) => {
              const Icon = card.icon;
              const title = t(card.titleKey);
              const prompt = t(card.promptKey);
              return (
                <button
                  key={card.titleKey}
                  type="button"
                  onClick={() => handleStarterCardClick({ title, prompt })}
                  className="group p-4 rounded-2xl bg-surface hover:bg-elevated border border-hairline hover:border-strong transition-[background-color,border-color,color,opacity,transform] duration-[var(--dur-base)] ease-spring active:scale-[0.985] space-y-2 shadow-sm"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 text-[13px] font-semibold text-ink-primary">
                      <Icon className="h-4 w-4 text-accent-warm shrink-0" />
                      <span>{title}</span>
                    </div>
                    <Badge variant="neutral" className="text-[10px]">
                      {t(card.badgeKey)}
                    </Badge>
                  </div>
                  <p className="text-[12px] leading-relaxed text-ink-secondary line-clamp-2">
                    {prompt}
                  </p>
                </button>
              );
            })}
          </div>
        </div>
      </div>
    );
  }

  const isPhaseActive =
    harnessPhase !== "completed" &&
    harnessPhase !== "cancelled" &&
    harnessPhase !== "failed" &&
    harnessPhase !== "interrupted" &&
    harnessPhase !== "idle";

  return (
    <div className="relative flex-1 min-h-0 flex flex-col">
      <div
        ref={scrollContainerRef}
        onScroll={handleScroll}
        className="flex-1 overflow-y-auto px-4 sm:px-6 pt-6 pb-8"
      >
        <div className="mx-auto w-full max-w-[780px]">
          {activePath.length === 0 && (emptyView === "main" || emptyView === "side") && (
            <div className="space-y-1 text-left text-[13px] leading-relaxed text-ink-secondary">
              <p>{t(emptyView === "side" ? "side.emptyHint" : "chat.emptyHint")}</p>
              {emptyView === "side" && !contextEndMessageId && <p>{t("side.noSharedMessages")}</p>}
              <button type="button" onClick={onOpenSettings}
                className="rounded text-xs text-ink-secondary underline underline-offset-2 hover:text-ink-primary">
                {hasApiKey ? t("chat.gatewayBadge", { label: gatewayLabel || t("chat.connected") }) : t("chat.configureGatewayTitle")}
              </button>
            </div>
          )}
          {virtualWindow.topSpacerPx > 0 && (
            <div
              aria-hidden="true"
              style={{ height: `${virtualWindow.topSpacerPx}px` }}
            />
          )}

          <div className="space-y-6">
            {virtualWindow.visibleIndices.map((idx) => {
              const msg = activePath[idx];
              if (!msg) return null;
              const parent = msg.parentId ? nodes[msg.parentId] : null;
              const siblings = parent ? parent.childrenIds : [msg.id];
              const siblingIndex = siblings.indexOf(msg.id);
              const hasSiblings = parent !== null && siblings.length > 1;
              const isStreamingThis =
                streamingMessageId === msg.id && isPhaseActive;
              const branchDir = parent
                ? branchDirByParent[parent.id]
                : undefined;

              const msgWarnings = groundingWarningsByMessage?.[msg.id] ?? [];

              return (
                <div key={msg.id} className="space-y-2">
                  <ChatMessageItem
                    msg={msg}
                    botName={msg.botId ? groupBots?.find((bot) => bot.id === msg.botId)?.name : undefined}
                    parentId={parent ? parent.id : null}
                    siblings={siblings}
                    siblingIndex={siblingIndex}
                    hasSiblings={hasSiblings}
                    branchDir={branchDir}
                    isStreamingThis={isStreamingThis}
                    harnessPhase={isStreamingThis ? harnessPhase : "idle"}
                    highlighted={highlightedMessageId === msg.id}
                    locatableMessageIds={locatableMessageIds}
                    interruptedRun={interruptedByMessage[msg.id] ?? null}
                    onContinueInterruptedRun={
                      onContinueInterruptedRun
                        ? handleContinueInterruptedRun
                        : undefined
                    }
                    onSwitchBranch={handleSwitchBranch}
                    onRetryWithModel={handleRetryWithModel}
                    onForkFromMessage={onForkFromMessage && handleForkFromMessage}
                    referenceOnly={referenceIds.has(msg.id)}
                    onReturnToParent={onReturnToParent}
                    onToggleMute={handleToggleMute}
                    onPreviewArtifact={handlePreviewArtifact}
                    onLocateMessage={handleLocateMessage}
                    onMeasureHeight={handleMeasureHeight}
                  />
                  {msg.id === referenceEnd && (
                    <p className="mt-2 border-t border-hairline pt-2 text-xs text-ink-secondary">{t("side.referenceEnd")}</p>
                  )}
                  {msgWarnings.length > 0 && (
                    <div data-testid={`grounding-warning-${msg.id}`} role="status" className="rounded-xl border border-accent-warm/45 bg-[var(--accent-warm-soft)]/55 px-3 py-2 text-[11.5px] text-accent-warm space-y-1">
                      <div className="flex items-center gap-1.5 font-semibold">
                        <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                        <span>{tr("grounding.chatWarningBadge", { count: msgWarnings.length })}</span>
                      </div>
                      <ul className="list-disc pl-4 space-y-0.5 text-ink-secondary">
                        {msgWarnings.map((warn, wIdx) => <li key={wIdx}>{warn}</li>)}
                      </ul>
                    </div>
                  )}
                </div>
              );
            })}
          </div>

          {virtualWindow.bottomSpacerPx > 0 && <div aria-hidden="true" style={{ height: `${virtualWindow.bottomSpacerPx}px` }} />}
          {workflowPlanSlot && <div data-testid="chat-workflow-plan-slot" className="mt-4">{workflowPlanSlot}</div>}

          {/* Delegated Sub-Run & Evidence Cards from run_trace (6.3) */}
          {visibleTraceDelegates.length > 0 && (
            <div className="mt-4 rounded-2xl border border-hairline bg-subtle/40 px-3.5 py-2.5">
              <button
                type="button"
                aria-expanded={delegatesExpanded}
                onClick={() => setDelegatesExpanded((v) => !v)}
                className="flex w-full items-center justify-between gap-2 text-left text-[12px] font-medium text-ink-primary"
              >
                <span className="inline-flex items-center gap-1.5">
                  {delegatesExpanded ? (
                    <ChevronDown className="h-3.5 w-3.5 text-ink-muted" />
                  ) : (
                    <ChevronRight className="h-3.5 w-3.5 text-ink-muted" />
                  )}
                  <GitBranch className="h-3.5 w-3.5 text-accent-cool" />
                  <span>
                    {t("delegate.liveDelegations", {
                      count: visibleTraceDelegates.length,
                    })}
                  </span>
                </span>
              </button>
              {delegatesExpanded && (
                <div className="mt-2">
                  {visibleTraceDelegates.map((card) => (
                    <DelegateCard
                      key={card.id}
                      result={card}
                      conversationId={conversationId}
                      locatableMessageIds={locatableMessageIds}
                      onPreviewArtifact={handlePreviewArtifact}
                      onLocateMessage={handleLocateMessage}
                    />
                  ))}
                </div>
              )}
            </div>
          )}

          {/* Remembered Memory + 1-Click Undo Banners (6.6) */}
          {rememberedEntries.length > 0 && (
            <div className="mt-4 space-y-2">
              {undoMemoryError && (
                <div
                  role="alert"
                  className="rounded-xl bg-accent-rose/10 border border-accent-rose/30 px-3.5 py-2 text-[11.5px] text-accent-rose"
                >
                  {undoMemoryError}
                </div>
              )}
              {rememberedEntries.map((entry) => (
                <div
                  key={entry.id}
                  role="status"
                  aria-live="polite"
                  className="flex items-center justify-between gap-2.5 rounded-xl bg-surface border border-accent-warm/40 px-3.5 py-2 text-[12px] shadow-sm animate-surface-enter"
                >
                  <div className="flex items-center gap-2 min-w-0">
                    <Brain className="h-3.5 w-3.5 text-accent-warm shrink-0" />
                    <span className="font-medium text-ink-primary shrink-0">
                      {t("memory.rememberedLabel", { room: entry.room })}
                    </span>
                    <span className="text-ink-secondary truncate">
                      {entry.content}
                    </span>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <button
                      type="button"
                      disabled={undoingMemoryId === entry.id}
                      onClick={() => void handleUndoRemembered(entry)}
                      className="inline-flex items-center gap-1 h-6 px-2 rounded-md bg-[var(--accent-warm-soft)] text-accent-warm font-medium hover:opacity-90 disabled:opacity-50 transition-opacity"
                    >
                      <RotateCcw className="h-3 w-3" />
                      <span>{t("memory.undoRemember")}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() =>
                        setRememberedEntries((prev) =>
                          prev.filter((e) => e.id !== entry.id),
                        )
                      }
                      aria-label={t("memory.undoDismiss")}
                      className="p-0.5 rounded text-ink-muted hover:text-ink-primary transition-colors"
                    >
                      <X className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}

          <div ref={bottomRef} className="h-4" />
        </div>
      </div>

      {/* Scroll-lock jump button when user scrolls up */}
      {!autoFollow && (
        <div className="absolute bottom-3 left-1/2 -translate-x-1/2 z-20">
          <button
            type="button"
            onClick={() => {
              const el = scrollContainerRef.current;
              if (el) {
                scrollControllerRef.current?.jumpToLatest(el);
              } else {
                scrollControllerRef.current?.jumpToLatest(null);
                bottomRef.current?.scrollIntoView({
                  behavior: "smooth",
                  block: "end",
                });
              }
            }}
            className="inline-flex items-center gap-1.5 h-7 px-3 rounded-full bg-surface border border-hairline text-[11.5px] text-ink-primary shadow-popover hover:border-strong transition-[background-color,border-color,color,opacity,transform] duration-[var(--dur-fast)] active:scale-[0.97] animate-surface-enter"
          >
            <ArrowDown className="h-3 w-3 text-accent-warm" />
            <span>{t("chat.jumpToLatest")}</span>
          </button>
        </div>
      )}
    </div>
  );
}

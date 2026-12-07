/**
 * 职责：对话消息流主视图（O(log N) 虚拟滚动、自动吸底跟随、空态示例卡片、子运行委派轨迹与记忆一键撤销横幅）。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `./ChatMessageItem`、`./virtualList`、`./autoFollowScroll` 与 `@/core/transport`。
 * 核心不变量/约束：流式吸底期间直接通过 DOM 引用跟随而不触发额外全表重渲染；回调稳定化保持子项 `memo` 命中。
 */
import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertCircle, AlertTriangle, ArrowDown, Box, Brain, ChevronDown, ChevronRight,
  Code2, GitBranch, KeyRound, Layers, RefreshCw, RotateCcw, Sparkles, X,
} from "lucide-react";
import { recoveryActionForErrorCode } from "@/core/account/recovery";
import type { ArtifactPreview } from "@/core/artifacts";
import type { InterruptedRunInfo, MemoryEntry, MessageNode, RunPhase, Skill } from "@/core/bindings";
import { describeAppError } from "@/core/errors";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { logWarn } from "@/core/log";
import { ipc, isTauriRuntime } from "@/core/transport";
import { Presence, PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Button } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { createAutoFollowScrollController } from "@/features/chat/autoFollowScroll";
import { ChatMessageItem } from "@/features/chat/ChatMessageItem";
import { DelegateCard } from "@/features/chat/DelegateCard";
import { extractDelegateCardsFromContent, extractDelegateCardsFromTraceEvents, type ParsedDelegateResult } from "@/features/chat/delegateEvidence";
import { useGroupStore } from "@/features/chat/groupStore";
import { buildContinueInterruptedPrompt, indexInterruptedRunsByMessage } from "@/features/chat/interruptedRun";
import { resolveQuickPromptClick, selectChatDraft, useChatStore, useStreamingBufferStore } from "@/features/chat/store";
import {
  computeItemScrollOffset, computeVirtualWindow, DEFAULT_MESSAGE_GAP_PX, DEFAULT_OVERSCAN_ITEMS, estimateMessageHeight,
} from "@/features/chat/virtualList";

interface ChatStreamProps {
  emptyView: "examples" | "main" | "side" | null;
  conversationId: string | null;
  activePath: MessageNode[];
  nodes: Record<string, MessageNode>;
  activePreset: Skill | null;
  streamingMessageId: string | null;
  harnessPhase: RunPhase;
  phaseDetail?: string | null;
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
  onDeleteMessage?: (messageId: string) => void | Promise<void>;
  onPreviewArtifact: (artifact: ArtifactPreview) => void;
  onQuickPrompt: (prompt: string) => void;
  interruptedRuns?: InterruptedRunInfo[];
  onContinueInterruptedRun?: (prompt: string) => void;
  groundingWarningsByMessage?: Record<string, string[]>;
  workflowPlanSlot?: ReactNode;
  turnError?: unknown;
  purchaseUrl?: string | null;
  onDismissTurnError?: () => void;
  onRecoverySignIn?: () => void;
  onRetryTurn?: () => void;
}

const NO_SIBLINGS: readonly string[] = [];
const STARTER_CARDS: Array<{ icon: typeof Box; badgeKey: TranslationKey; titleKey: TranslationKey; promptKey: TranslationKey }> = [
  { icon: Box, badgeKey: "starter.shenron.badge", titleKey: "starter.shenron.title", promptKey: "starter.shenron.prompt" },
  { icon: Sparkles, badgeKey: "starter.dashboard.badge", titleKey: "starter.dashboard.title", promptKey: "starter.dashboard.prompt" },
  { icon: Code2, badgeKey: "starter.react.badge", titleKey: "starter.react.title", promptKey: "starter.react.prompt" },
  { icon: Layers, badgeKey: "starter.svg.badge", titleKey: "starter.svg.title", promptKey: "starter.svg.prompt" },
];

export function ChatStream({
  emptyView, conversationId, activePath, nodes, activePreset, streamingMessageId,
  harnessPhase, phaseDetail = null, hasApiKey, gatewayLabel, scrollSignal, onOpenSettings, onSwitchBranch,
  onRetryWithModel, onForkFromMessage, onReturnToParent, contextEndMessageId, onToggleMute, onDeleteMessage,
  onPreviewArtifact, onQuickPrompt, interruptedRuns, onContinueInterruptedRun, groundingWarningsByMessage, workflowPlanSlot,
  turnError = null, purchaseUrl = null, onDismissTurnError, onRecoverySignIn, onRetryTurn,
}: ChatStreamProps) {
  const { t, locale } = useI18n();
  const groupBots = useGroupStore((state) => (conversationId ? state.groups[conversationId]?.bots : undefined));
  const groupActiveRoundId = useGroupStore((state) => (conversationId ? state.groups[conversationId]?.activeRoundId : undefined));
  const activeBufferedKey = useStreamingBufferStore((s) => Object.keys(s.byMessageId).sort().join("\0"));
  const activeBufferedIds = useMemo(
    () => new Set(activeBufferedKey ? activeBufferedKey.split("\0") : []),
    [activeBufferedKey],
  );
  const activeBufferedIdsRef = useRef(activeBufferedIds);
  activeBufferedIdsRef.current = activeBufferedIds;
  const { referenceIds, referenceEnd } = useMemo(() => {
    const ids = new Set<string>();
    let node = contextEndMessageId ? nodes[contextEndMessageId] : undefined;
    while (node && !ids.has(node.id)) {
      ids.add(node.id);
      node = node.parentId ? nodes[node.parentId] : undefined;
    }
    const last = activePath.reduce<string | null>((end, m) => (ids.has(m.id) ? m.id : end), null);
    return { referenceIds: ids, referenceEnd: last };
  }, [activePath, contextEndMessageId, nodes]);

  const scrollContainerRef = useRef<HTMLDivElement>(null);
  const bottomRef = useRef<HTMLDivElement>(null);
  const [autoFollow, setAutoFollow] = useState(true);
  const [rememberedEntries, setRememberedEntries] = useState<MemoryEntry[]>([]);
  const [undoingMemoryId, setUndoingMemoryId] = useState<string | null>(null);
  const [undoMemoryError, setUndoMemoryError] = useState<string | null>(null);
  const [traceDelegateCards, setTraceDelegateCards] = useState<ParsedDelegateResult[]>([]);
  const [delegatesExpanded, setDelegatesExpanded] = useState(true);
  const [highlightedMessageId, setHighlightedMessageId] = useState<string | null>(null);
  const highlightTimerRef = useRef<number | null>(null);
  const locateRafRef = useRef<number | null>(null);
  const [pendingStarter, setPendingStarter] = useState<{ title: string; prompt: string } | null>(null);
  const [branchDirByParent, setBranchDirByParent] = useState<Record<string, -1 | 1>>({});

  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(720);
  const measuredHeightsRef = useRef<Map<string, number>>(new Map());
  const [measureVersion, setMeasureVersion] = useState(0);
  const streamingMessageIdRef = useRef<string | null>(streamingMessageId);
  streamingMessageIdRef.current = streamingMessageId;
  const scrollControllerRef = useRef<ReturnType<typeof createAutoFollowScrollController> | null>(null);
  if (scrollControllerRef.current === null) {
    scrollControllerRef.current = createAutoFollowScrollController({ onAutoFollowChange: setAutoFollow, onScrollTopChange: setScrollTop });
  }

  const callbacksRef = useRef({
    onSwitchBranch, onRetryWithModel, onForkFromMessage, onToggleMute, onDeleteMessage, onPreviewArtifact, onContinueInterruptedRun,
  });
  callbacksRef.current = {
    onSwitchBranch, onRetryWithModel, onForkFromMessage, onToggleMute, onDeleteMessage, onPreviewArtifact, onContinueInterruptedRun,
  };

  const interruptedByMessage = useMemo(() => indexInterruptedRunsByMessage(interruptedRuns), [interruptedRuns]);
  const handleContinueInterruptedRun = useCallback((info: InterruptedRunInfo) => {
    callbacksRef.current.onContinueInterruptedRun?.(buildContinueInterruptedPrompt(info, locale));
  }, [locale]);
  const handleSwitchBranch = useCallback((parentId: string, childId: string, dir: -1 | 1) => {
    setBranchDirByParent((prev) => ({ ...prev, [parentId]: dir }));
    callbacksRef.current.onSwitchBranch(parentId, childId);
  }, []);
  const handleRetryWithModel = useCallback((id: string) => callbacksRef.current.onRetryWithModel(id), []);
  const handleForkFromMessage = useCallback((id: string) => callbacksRef.current.onForkFromMessage?.(id), []);
  const handleToggleMute = useCallback((id: string, muted: boolean) => callbacksRef.current.onToggleMute(id, muted), []);
  const handleDeleteMessage = useCallback((id: string) => callbacksRef.current.onDeleteMessage?.(id), []);
  const handlePreviewArtifact = useCallback((artifact: ArtifactPreview) => callbacksRef.current.onPreviewArtifact(artifact), []);

  const handleMeasureHeight = useCallback((messageId: string, height: number) => {
    const prev = measuredHeightsRef.current.get(messageId);
    if (prev !== undefined && Math.abs(prev - height) < 2) return;
    measuredHeightsRef.current.set(messageId, height);
    if ((messageId === streamingMessageIdRef.current || activeBufferedIdsRef.current.has(messageId)) && scrollControllerRef.current?.isAutoFollowing()) {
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

  useEffect(() => {
    if (!conversationId || streamingMessageId) return;
    let active = true;
    void ipc.getRunTrace({ conversationId, limit: 200 })
      .then((events) => { if (active) setTraceDelegateCards(extractDelegateCardsFromTraceEvents(events)); })
      .catch((err) => logWarn("chat", "load_delegated_sub_run_trace_failed", err));
    void ipc.listConversationToolCalls(conversationId)
      .then((items) => { if (active) useChatStore.getState().setPersistedToolCalls(conversationId, items); })
      .catch((err) => logWarn("chat", "load_persisted_tool_calls_failed", err));
    return () => { active = false; };
  }, [conversationId, streamingMessageId, activePath.length]);

  const locatableMessageIds = useMemo(() => new Set(activePath.map((m) => m.id)), [activePath]);
  const inlineDelegateRunIds = useMemo(() => {
    const ids = new Set<string>();
    if (traceDelegateCards.length === 0) return ids;
    for (const msg of activePath) {
      if (msg.role === "user" || msg.id === streamingMessageId || activeBufferedIds.has(msg.id)) continue;
      for (const c of extractDelegateCardsFromContent(msg.content, msg.id).cards) {
        if (c.runId) ids.add(c.runId);
      }
    }
    return ids;
  }, [activePath, streamingMessageId, activeBufferedIds, traceDelegateCards.length]);
  const visibleTraceDelegates = useMemo(
    () => traceDelegateCards.filter((card) => !card.runId || !inlineDelegateRunIds.has(card.runId)),
    [traceDelegateCards, inlineDelegateRunIds],
  );

  useEffect(() => () => {
    if (highlightTimerRef.current !== null) window.clearTimeout(highlightTimerRef.current);
    if (locateRafRef.current !== null) window.cancelAnimationFrame(locateRafRef.current);
  }, []);

  const itemIds = useMemo(() => activePath.map((m) => m.id), [activePath]);
  const estimatedHeights = useMemo(() => activePath.map((m) => estimateMessageHeight(m)), [activePath]);

  const handleLocateMessage = useCallback((targetMessageId: string) => {
    setHighlightedMessageId(targetMessageId);
    if (highlightTimerRef.current !== null) window.clearTimeout(highlightTimerRef.current);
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
            itemIds, estimatedHeights, measuredHeights: measuredHeightsRef.current, targetIndex: targetIdx, gapPx: DEFAULT_MESSAGE_GAP_PX,
          });
          scrollControllerRef.current?.pauseForLocate(offset, container);
          locateRafRef.current = window.requestAnimationFrame(() => {
            locateRafRef.current = null;
            scrollContainerRef.current?.querySelector<HTMLElement>(selector)?.scrollIntoView({ behavior: "smooth", block: "center" });
          });
        }
      }
    } else {
      scrollControllerRef.current?.pauseForLocate(0, null);
    }
    highlightTimerRef.current = window.setTimeout(() => {
      highlightTimerRef.current = null;
      setHighlightedMessageId((curr) => (curr === targetMessageId ? null : curr));
    }, 2000);
  }, [itemIds, estimatedHeights]);

  useEffect(() => {
    if (!conversationId) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    void ipc.listen("memory:remembered", (payload) => {
      if (!active || payload.conversationId !== conversationId) return;
      setRememberedEntries((prev) => (prev.some((e) => e.id === payload.entry.id) ? prev : [...prev, payload.entry]));
    }).then((fn) => { if (!active) fn(); else unlisten = fn; })
      .catch((err) => logWarn("chat", "subscribe_memory_remembered_failed", err));
    return () => { active = false; unlisten?.(); };
  }, [conversationId]);

  const handleUndoRemembered = useCallback(async (entry: MemoryEntry) => {
    setUndoingMemoryId(entry.id);
    setUndoMemoryError(null);
    try {
      await ipc.deleteMemory({ palaceId: entry.palaceId, entryId: entry.id });
      setRememberedEntries((prev) => prev.filter((e) => e.id !== entry.id));
    } catch (err) {
      setUndoMemoryError(describeAppError(err, t).summary);
      logWarn("chat", "undo_remembered_memory_failed", err);
    } finally {
      setUndoingMemoryId((curr) => (curr === entry.id ? null : curr));
    }
  }, [t]);

  useEffect(() => { scrollControllerRef.current?.jumpToLatest(scrollContainerRef.current); }, [scrollSignal]);

  useEffect(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    const updateHeight = () => { if (el.clientHeight > 0) setViewportHeight(el.clientHeight); };
    updateHeight();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(updateHeight);
    observer.observe(el);
    return () => observer.disconnect();
  }, [activePath.length === 0]);

  const pinnedIndex = useMemo(() => {
    if (!highlightedMessageId) return null;
    const idx = itemIds.indexOf(highlightedMessageId);
    return idx >= 0 ? idx : null;
  }, [itemIds, highlightedMessageId]);

  const virtualWindow = useMemo(() => computeVirtualWindow({
    itemIds, estimatedHeights, measuredHeights: measuredHeightsRef.current, scrollTop, viewportHeight,
    overscan: DEFAULT_OVERSCAN_ITEMS, gapPx: DEFAULT_MESSAGE_GAP_PX, stickyBottom: autoFollow, pinnedIndex,
  }), [itemIds, estimatedHeights, measureVersion, scrollTop, viewportHeight, autoFollow, pinnedIndex]);

  const handleScroll = useCallback(() => scrollControllerRef.current?.handleScroll(scrollContainerRef.current), []);

  useEffect(() => {
    const controller = scrollControllerRef.current;
    if (!controller?.isAutoFollowing()) return;
    const el = scrollContainerRef.current;
    if (el) controller.followIfActive(el);
    else bottomRef.current?.scrollIntoView({ behavior: streamingMessageId ? "auto" : "smooth", block: "end" });
  }, [activePath.length, streamingMessageId, autoFollow, measureVersion]);

  if (activePath.length === 0 && emptyView === "examples" && turnError == null) {
    return (
      <div className="flex-1 overflow-y-auto px-5 sm:px-8 py-10 flex items-center justify-center">
        <div className="w-full max-w-[700px] text-center space-y-6 animate-surface-enter">
          {(activePreset || hasApiKey) && (
            <div className="flex flex-wrap items-center justify-center gap-2">
              {activePreset && (
                <div className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-surface border border-hairline text-[12px] text-ink-secondary shadow-sm">
                  <Sparkles className="h-3.5 w-3.5 text-accent-warm" />
                  <span>{t("chat.skillBadge", { title: activePreset.title })}</span>
                </div>
              )}
              {hasApiKey && (
                <button type="button" onClick={onOpenSettings}
                  className="inline-flex items-center gap-2 px-3 py-1 rounded-full bg-surface hover:bg-elevated border border-hairline text-[12px] text-ink-secondary transition-colors shadow-sm">
                  <span className="h-2 w-2 rounded-full bg-accent-emerald" />
                  <span>{t("chat.gatewayBadge", { label: gatewayLabel || t("chat.connected") })}</span>
                </button>
              )}
            </div>
          )}

          <div className="space-y-2.5">
            <h1 className="text-[28px] sm:text-[34px] font-semibold tracking-tight text-ink-primary leading-[1.15]">{t("chat.heroTitle")}</h1>
            <p className="text-[14px] text-ink-secondary max-w-[520px] mx-auto leading-relaxed">
              {t("chat.heroDescBeforeStudio")}
              <span className="font-medium text-ink-primary">{t("studio.title")}</span>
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
                  <div className="text-[12.5px] font-semibold text-ink-primary truncate">{t("chat.configureGatewayTitle")}</div>
                  <div className="text-[11.5px] text-ink-muted truncate">{t("chat.configureGatewaySubtitle")}</div>
                </div>
              </div>
              <Button variant="accent" size="sm" className="shrink-0 whitespace-nowrap" onClick={onOpenSettings}>{t("common.connect")}</Button>
            </div>
          )}

          {pendingStarter && (
            <div role="status" className="mx-auto max-w-[560px] flex flex-wrap items-center justify-between gap-2.5 rounded-2xl bg-surface border border-accent-warm/45 px-4 py-2.5 text-left shadow-sm animate-surface-enter">
              <div className="text-[12px] text-ink-primary min-w-0">
                <span className="font-medium">{t("chat.unsentDraftNotice")}</span>{" "}
                <span className="text-ink-secondary">
                  {t(hasApiKey ? "chat.sendStarterConfirm" : "chat.loadStarterConfirm", { title: pendingStarter.title })}
                </span>
              </div>
              <div className="flex items-center gap-1.5 shrink-0">
                <Button variant="accent" size="xs" onClick={confirmPendingStarter}>
                  {t(hasApiKey ? "chat.sendStarterKeepDraft" : "chat.useStarter")}
                </Button>
                <Button variant="ghost" size="xs" onClick={() => setPendingStarter(null)}>{t("common.cancel")}</Button>
              </div>
            </div>
          )}

          <div className="grid grid-cols-[repeat(auto-fit,minmax(230px,1fr))] gap-3 pt-1 text-left">
            {STARTER_CARDS.map((card) => {
              const Icon = card.icon;
              const title = t(card.titleKey);
              const prompt = t(card.promptKey);
              return (
                <button key={card.titleKey} type="button" onClick={() => handleStarterCardClick({ title, prompt })}
                  className={cn("group p-4 rounded-2xl bg-surface hover:bg-elevated border border-hairline hover:border-strong duration-base ease-spring active:scale-[0.985] space-y-2 shadow-sm", PRESS_TRANSITION)}>
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 text-[13px] font-semibold text-ink-primary">
                      <Icon className="h-4 w-4 text-accent-warm shrink-0" /><span>{title}</span>
                    </div>
                    <Badge variant="neutral" className="text-[10px]">{t(card.badgeKey)}</Badge>
                  </div>
                  <p className="text-[12px] leading-relaxed text-ink-secondary line-clamp-2">{prompt}</p>
                </button>
              );
            })}
          </div>
        </div>
      </div>
    );
  }

  const isPhaseActive = !["completed", "cancelled", "failed", "interrupted", "idle"].includes(harnessPhase);
  const canDeleteLeaf = Boolean(
    onDeleteMessage && !isPhaseActive && streamingMessageId === null && activeBufferedIds.size === 0 && !groupActiveRoundId,
  );

  return (
    <div className="relative flex-1 min-h-0 flex flex-col">
      <div ref={scrollContainerRef} onScroll={handleScroll} className="flex-1 overflow-y-auto px-4 sm:px-6 pt-6 pb-8">
        <div className="mx-auto w-full max-w-thread">
          {activePath.length === 0 && (emptyView === "main" || emptyView === "side") && (
            <div className="space-y-1 text-left text-[13px] leading-relaxed text-ink-secondary">
              <p>{t(emptyView === "side" ? "side.emptyHint" : "chat.emptyHint")}</p>
              {emptyView === "side" && !contextEndMessageId && <p>{t("side.noSharedMessages")}</p>}
              <button type="button" onClick={onOpenSettings} className="rounded text-xs text-ink-secondary underline underline-offset-2 hover:text-ink-primary">
                {hasApiKey ? t("chat.gatewayBadge", { label: gatewayLabel || t("chat.connected") }) : t("chat.configureGatewayTitle")}
              </button>
            </div>
          )}
          {virtualWindow.topSpacerPx > 0 && <div aria-hidden="true" style={{ height: `${virtualWindow.topSpacerPx}px` }} />}

          <div className="space-y-6">
            {virtualWindow.visibleIndices.map((idx) => {
              const msg = activePath[idx];
              if (!msg) return null;
              const parent = msg.parentId ? nodes[msg.parentId] : null;
              const siblings = parent ? parent.childrenIds : NO_SIBLINGS;
              const isBufferedStreaming = activeBufferedIds.has(msg.id);
              const isStreamingThis = (streamingMessageId === msg.id && isPhaseActive) || isBufferedStreaming;
              const effectivePhase: RunPhase = streamingMessageId === msg.id && isPhaseActive
                ? harnessPhase
                : isBufferedStreaming
                  ? (isPhaseActive ? harnessPhase : "streaming")
                  : "idle";
              const msgWarnings = groundingWarningsByMessage?.[msg.id] ?? [];

              return (
                <div key={msg.id} className="space-y-2">
                  <ChatMessageItem msg={msg}
                    bot={msg.botId ? groupBots?.find((bot) => bot.id === msg.botId) : undefined}
                    parentId={parent ? parent.id : null} siblings={siblings} siblingIndex={siblings.indexOf(msg.id)}
                    hasSiblings={parent !== null && siblings.length > 1}
                    branchDir={parent ? branchDirByParent[parent.id] : undefined}
                    isStreamingThis={isStreamingThis} harnessPhase={effectivePhase}
                    phaseDetail={isStreamingThis ? phaseDetail : null}
                    highlighted={highlightedMessageId === msg.id} locatableMessageIds={locatableMessageIds}
                    interruptedRun={interruptedByMessage[msg.id] ?? null}
                    onContinueInterruptedRun={onContinueInterruptedRun ? handleContinueInterruptedRun : undefined}
                    onSwitchBranch={handleSwitchBranch} onRetryWithModel={handleRetryWithModel}
                    onForkFromMessage={onForkFromMessage && handleForkFromMessage}
                    referenceOnly={referenceIds.has(msg.id)} onReturnToParent={onReturnToParent}
                    onToggleMute={handleToggleMute}
                    onDeleteMessage={canDeleteLeaf ? handleDeleteMessage : undefined}
                    isLeaf={msg.childrenIds.length === 0}
                    onPreviewArtifact={handlePreviewArtifact}
                    onLocateMessage={handleLocateMessage} onMeasureHeight={handleMeasureHeight} />
                  {msg.id === referenceEnd && (
                    <p className="mt-2 border-t border-hairline pt-2 text-xs text-ink-secondary">{t("side.referenceEnd")}</p>
                  )}
                  {msgWarnings.length > 0 && (
                    <div data-testid={`grounding-warning-${msg.id}`} role="status" className="rounded-xl border border-accent-warm/45 bg-[var(--accent-warm-soft)]/55 px-3 py-2 text-[11.5px] text-accent-warm space-y-1">
                      <div className="flex items-center gap-1.5 font-semibold">
                        <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                        <span>{t("grounding.chatWarningBadge", { count: msgWarnings.length })}</span>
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
          {turnError != null && (() => {
            const errView = describeAppError(turnError, t);
            const recovery = recoveryActionForErrorCode(errView.code);
            const desktop = isTauriRuntime();
            const ctaClass = cn("inline-flex items-center gap-1.5 h-7 px-3 rounded-lg bg-accent-warm text-white text-xs font-medium hover:opacity-90 active:scale-[0.98] duration-fast shrink-0", PRESS_TRANSITION);
            const handleRecoveryClick = () => {
              if (recovery?.kind === "top_up") {
                if (desktop) void ipc.openNoexpPage("purchase").catch((err) => { logWarn("account", "chat_open_purchase_failed", err); onOpenSettings(); });
                else onOpenSettings();
              } else if (recovery?.kind === "sign_in") {
                (onRecoverySignIn ?? onOpenSettings)();
              } else {
                onOpenSettings();
              }
            };
            return (
              <div data-testid="chat-turn-error-card" data-error-code={errView.code} role="alert"
                className="mt-4 rounded-xl border border-accent-rose/35 bg-surface px-4 py-3 text-xs space-y-2.5 animate-surface-enter">
                <div className="flex items-start justify-between gap-2">
                  <div className="flex items-start gap-2 min-w-0">
                    <AlertCircle className="h-4 w-4 text-accent-rose shrink-0 mt-0.5" />
                    <div className="min-w-0 space-y-0.5">
                      <div className="font-medium text-ink-primary">{errView.summary}</div>
                      <div className="text-ink-secondary">{errView.nextStep}</div>
                      {recovery?.kind === "top_up" && <div className="text-[11px] text-ink-muted">{t("account.minimumTopUpHint")}</div>}
                    </div>
                  </div>
                  {onDismissTurnError && (
                    <button type="button" onClick={onDismissTurnError} aria-label={t("common.close")} className="p-0.5 rounded text-ink-muted hover:text-ink-primary shrink-0">
                      <X className="h-3.5 w-3.5" />
                    </button>
                  )}
                </div>
                <div className="flex flex-wrap items-center justify-between gap-2 pt-1.5 border-t border-hairline">
                  <span className="font-mono text-[11px] text-ink-muted">{errView.code}</span>
                  <div className="flex flex-wrap items-center gap-2">
                    {recovery && (recovery.kind === "top_up" && !desktop && purchaseUrl ? (
                      <a data-testid="chat-error-recovery-cta" data-recovery-kind="top_up" href={purchaseUrl} target="_blank" rel="noopener noreferrer" className={ctaClass}>{t(recovery.labelKey)}</a>
                    ) : (
                      <button type="button" data-testid="chat-error-recovery-cta" data-recovery-kind={recovery.kind} onClick={handleRecoveryClick} className={ctaClass}>{t(recovery.labelKey)}</button>
                    ))}
                    {onRetryTurn && <Button variant="outline" size="xs" data-testid="chat-error-retry-btn" onClick={onRetryTurn}><RefreshCw className="h-3 w-3" />{t("common.retry")}</Button>}
                  </div>
                </div>
              </div>
            );
          })()}
          <Presence testId="chat-workflow-plan-slot" className="mt-4">{workflowPlanSlot}</Presence>

          {visibleTraceDelegates.length > 0 && (
            <div className="mt-4 rounded-2xl border border-hairline bg-subtle/40 px-3.5 py-2.5">
              <button type="button" aria-expanded={delegatesExpanded} onClick={() => setDelegatesExpanded((v) => !v)}
                className="flex w-full items-center justify-between gap-2 text-left text-[12px] font-medium text-ink-primary">
                <span className="inline-flex items-center gap-1.5">
                  {delegatesExpanded ? <ChevronDown className="h-3.5 w-3.5 text-ink-muted" /> : <ChevronRight className="h-3.5 w-3.5 text-ink-muted" />}
                  <GitBranch className="h-3.5 w-3.5 text-accent-cool" />
                  <span>{t("delegate.liveDelegations", { count: visibleTraceDelegates.length })}</span>
                </span>
              </button>
              {delegatesExpanded && (
                <div className="mt-2">
                  {visibleTraceDelegates.map((card) => (
                    <DelegateCard key={card.id} result={card} conversationId={conversationId}
                      locatableMessageIds={locatableMessageIds} onPreviewArtifact={handlePreviewArtifact} onLocateMessage={handleLocateMessage} />
                  ))}
                </div>
              )}
            </div>
          )}

          {rememberedEntries.length > 0 && (
            <div className="mt-4 space-y-2">
              {undoMemoryError && (
                <div role="alert" className="rounded-xl bg-accent-rose/10 border border-accent-rose/30 px-3.5 py-2 text-[11.5px] text-accent-rose">
                  {undoMemoryError}
                </div>
              )}
              {rememberedEntries.map((entry) => (
                <div key={entry.id} role="status" aria-live="polite" className="flex items-center justify-between gap-2.5 rounded-xl bg-surface border border-accent-warm/40 px-3.5 py-2 text-[12px] shadow-sm animate-surface-enter">
                  <div className="flex items-center gap-2 min-w-0">
                    <Brain className="h-3.5 w-3.5 text-accent-warm shrink-0" />
                    <span className="font-medium text-ink-primary shrink-0">{t("memory.rememberedLabel", { room: entry.room })}</span>
                    <span className="text-ink-secondary truncate">{entry.content}</span>
                  </div>
                  <div className="flex items-center gap-1.5 shrink-0">
                    <button type="button" disabled={undoingMemoryId === entry.id} onClick={() => void handleUndoRemembered(entry)}
                      className="inline-flex items-center gap-1 h-6 px-2 rounded-md bg-[var(--accent-warm-soft)] text-accent-warm font-medium hover:opacity-90 disabled:opacity-50 transition-opacity">
                      <RotateCcw className="h-3 w-3" /><span>{t("memory.undoRemember")}</span>
                    </button>
                    <button type="button" onClick={() => setRememberedEntries((prev) => prev.filter((e) => e.id !== entry.id))}
                      aria-label={t("memory.undoDismiss")} className="p-0.5 rounded text-ink-muted hover:text-ink-primary transition-colors">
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

      {!autoFollow && (
        <div className="absolute bottom-3 left-1/2 -translate-x-1/2 z-20">
          <button type="button" onClick={() => {
            const el = scrollContainerRef.current;
            if (el) scrollControllerRef.current?.jumpToLatest(el);
            else {
              scrollControllerRef.current?.jumpToLatest(null);
              bottomRef.current?.scrollIntoView({ behavior: "smooth", block: "end" });
            }
          }} className={cn("inline-flex items-center gap-1.5 h-7 px-3 rounded-full bg-surface border border-hairline text-[11.5px] text-ink-primary shadow-popover hover:border-strong duration-fast active:scale-[0.97] animate-surface-enter", PRESS_TRANSITION)}>
            <ArrowDown className="h-3 w-3 text-accent-warm" /><span>{t("chat.jumpToLatest")}</span>
          </button>
        </div>
      )}
    </div>
  );
}

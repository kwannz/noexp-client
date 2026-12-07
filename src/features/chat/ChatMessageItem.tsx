/**
 * 职责：单条对话消息项渲染（用户气泡/助手正文、分支切换、实时思考轨迹、子代理卡片、中断续跑、上下文静默与计费尾注）。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `./MarkdownMessage`、`./StreamingMessage`、`./DelegateCard`、`./store` 与 `@/ui/primitives`。
 * 核心不变量/约束：`memo` 隔离非流式历史节点实现 60Hz 零重渲染；流式增量由 `<StreamingMessage>` 局部订阅，`ResizeObserver` 同步高度。
 */
import { memo, useEffect, useMemo, useRef, useState } from "react";
import {
  AlertTriangle, AudioLines, Check, ChevronLeft, ChevronRight, Copy, Download,
  Eye, EyeOff, GitBranch, Play, Presentation, RefreshCw, Trash2,
} from "lucide-react";
import type { ArtifactPreview } from "@/core/artifacts";
import type { GroupBot, InterruptedRunInfo, MessageNode, RunPhase } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Tooltip } from "@/ui/primitives";
import { cn, copyToClipboard, formatTokens, formatUsd } from "@/ui/utils";
import { botInitials, parseBotProfileMeta, resolveBotAvatarColor } from "@/features/chat/groupBotMeta";
import { DelegateCard } from "@/features/chat/DelegateCard";
import { extractDelegateCardsFromContent, replyDeckArtifact, replyNarrationArtifact } from "@/features/chat/delegateEvidence";
import { MarkdownMessage } from "@/features/chat/MarkdownMessage";
import { ReasoningCard } from "@/features/chat/ReasoningAndTrace";
import { StreamingMessage } from "@/features/chat/StreamingMessage";
import { useChatStore, useStreamingBufferStore } from "@/features/chat/store";
import { fromPersistedToolCall, ToolExecutionList } from "@/features/chat/ToolExecutionCard";

const COPY_FEEDBACK_RESET_MS = 1800;

function CopyMessageButton({ messageId, content }: { messageId: string; content: string }) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);
  const resetTimerRef = useRef<number | null>(null);
  useEffect(() => () => { if (resetTimerRef.current !== null) window.clearTimeout(resetTimerRef.current); }, []);

  const handleCopy = async () => {
    const live = useStreamingBufferStore.getState().byMessageId[messageId]?.content || content;
    if (!live || !(await copyToClipboard(live))) return;
    setCopied(true);
    if (resetTimerRef.current !== null) window.clearTimeout(resetTimerRef.current);
    resetTimerRef.current = window.setTimeout(() => { resetTimerRef.current = null; setCopied(false); }, COPY_FEEDBACK_RESET_MS);
  };

  return (
    <Tooltip label={copied ? t("common.copied") : t("chat.copyMessage")} side="top">
      <button type="button" onClick={() => void handleCopy()}
        className={cn("inline-flex items-center gap-1 h-6 px-2 rounded-md text-[11px] text-ink-secondary hover:text-ink-primary hover:bg-subtle duration-fast active:scale-[0.97]", PRESS_TRANSITION)}>
        {copied ? (
          <><Check key="copied" className="h-3 w-3 text-accent-emerald animate-icon-morph" /><span className="text-accent-emerald">{t("common.copied")}</span></>
        ) : (
          <><Copy key="copy" className="h-3 w-3" /><span>{t("common.copy")}</span></>
        )}
      </button>
    </Tooltip>
  );
}

export interface ChatMessageItemProps {
  msg: MessageNode;
  parentId: string | null;
  siblings: ReadonlyArray<string>;
  siblingIndex: number;
  hasSiblings: boolean;
  branchDir: -1 | 1 | undefined;
  isStreamingThis: boolean;
  harnessPhase: RunPhase;
  phaseDetail?: string | null;
  highlighted?: boolean;
  locatableMessageIds?: ReadonlySet<string>;
  interruptedRun?: InterruptedRunInfo | null;
  onContinueInterruptedRun?: (info: InterruptedRunInfo) => void;
  onSwitchBranch: (parentId: string, childId: string, dir: -1 | 1) => void;
  onRetryWithModel: (assistantMessageId: string) => void;
  onForkFromMessage?: (messageId: string) => void;
  referenceOnly?: boolean;
  onReturnToParent?: (text: string) => void;
  onToggleMute: (messageId: string, muted: boolean) => void;
  onDeleteMessage?: (messageId: string) => void | Promise<void>;
  isLeaf?: boolean;
  onPreviewArtifact: (artifact: ArtifactPreview) => void;
  onLocateMessage?: (messageId: string) => void;
  onMeasureHeight: (messageId: string, height: number) => void;
  bot?: GroupBot;
  botName?: string;
}

export const ChatMessageItem = memo(function ChatMessageItem({
  msg, parentId, siblings, siblingIndex, hasSiblings, branchDir, isStreamingThis,
  harnessPhase, phaseDetail = null, highlighted = false, locatableMessageIds, interruptedRun = null,
  onContinueInterruptedRun, onSwitchBranch, onRetryWithModel, onForkFromMessage,
  referenceOnly = false, onReturnToParent, onToggleMute, onDeleteMessage, isLeaf = false,
  onPreviewArtifact, onLocateMessage, onMeasureHeight, bot, botName,
}: ChatMessageItemProps) {
  const persistedTools = useChatStore((s) => s.persistedToolCalls[msg.conversationId]?.[msg.id]);
  const normalizedPersistedTools = useMemo(
    () => (persistedTools ? persistedTools.map(fromPersistedToolCall) : []),
    [persistedTools],
  );
  const { t } = useI18n();
  const articleRef = useRef<HTMLElement>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const extractedDelegates = useMemo(
    () => (msg.role === "user" || isStreamingThis ? { cards: [], remainingText: msg.content } : extractDelegateCardsFromContent(msg.content, msg.id)),
    [msg.role, msg.content, msg.id, isStreamingThis],
  );

  useEffect(() => {
    const el = articleRef.current;
    if (!el) return;
    const report = () => {
      const h = el.getBoundingClientRect().height;
      if (h > 0) onMeasureHeight(msg.id, Math.ceil(h));
    };
    report();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(report);
    observer.observe(el);
    return () => observer.disconnect();
  }, [msg.id, onMeasureHeight]);

  const canReplyStudio = msg.role === "assistant" && Boolean(extractedDelegates.remainingText.trim()) && !isStreamingThis;
  const botMeta = bot ? parseBotProfileMeta(bot.role) : null;
  const botPalette = bot ? resolveBotAvatarColor(bot) : null;
  const resolvedBotName = bot?.name ?? botName;
  const authorLabel = msg.role === "user"
    ? t("common.you")
    : msg.role === "tool"
      ? t("delegate.toolRoleLabel")
      : msg.botId ? `${resolvedBotName ?? t("group.formerMember")} · ${msg.model ?? ""}` : (msg.model ?? t("common.assistant"));

  return (
    <article ref={articleRef} data-message-id={msg.id} className={cn(
      "group relative transition-[opacity,border-color] duration-base rounded-2xl",
      msg.mutedFromContext && "opacity-50 hover:opacity-80",
      branchDir === -1 && "animate-branch-left",
      branchDir === 1 && "animate-branch-right",
      highlighted && "ring-2 ring-accent-warm/50 bg-[var(--accent-warm-soft)]/25 p-2 -mx-2",
    )}>
      <div className={cn("flex items-center justify-between gap-2 mb-1.5", msg.role === "user" && "flex-row-reverse")}>
        <div className="flex items-center gap-2 min-w-0">
          {msg.botId && botPalette ? (
            <div className="flex items-center gap-2 min-w-0">
              <span className={cn("grid h-5 w-5 shrink-0 place-items-center rounded-full text-[10px] font-semibold", botPalette.bg, botPalette.text)}>
                {botInitials(bot?.name ?? "B")}
              </span>
              <span className="text-xs font-semibold text-ink-primary truncate">{bot?.name}</span>
              <span className="text-[11px] text-ink-muted truncate">{botMeta?.specialty || msg.model || ""}</span>
            </div>
          ) : (
            <span className="text-[11.5px] font-medium text-ink-muted">{authorLabel}</span>
          )}
          {msg.mutedFromContext && (
            <Badge variant="neutral" className="text-[10px]">
              <EyeOff className="h-2.5 w-2.5" />{t("chat.excludedFromContext")}
            </Badge>
          )}
          {interruptedRun && !isStreamingThis && (
            <Badge variant="neutral" className="text-[10px] border-accent-warm/45 text-accent-warm bg-[var(--accent-warm-soft)]/60">
              <AlertTriangle className="h-2.5 w-2.5" />{t("chat.runInterruptedBadge")}
            </Badge>
          )}
        </div>

        {!referenceOnly && hasSiblings && parentId && (
          <div className="inline-flex items-center gap-0.5 rounded-md bg-surface border border-hairline px-1 py-0.5">
            <button type="button" disabled={siblingIndex <= 0} onClick={() => onSwitchBranch(parentId, siblings[siblingIndex - 1], -1)}
              className={cn("p-0.5 rounded text-ink-secondary hover:text-ink-primary disabled:opacity-30 active:scale-95 duration-fast", PRESS_TRANSITION)}
              aria-label={t("chat.previousBranchAria")}>
              <ChevronLeft className="h-3 w-3" />
            </button>
            <span className="font-mono text-[11px] tabular-nums text-ink-primary px-1">{siblingIndex + 1}/{siblings.length}</span>
            <button type="button" disabled={siblingIndex >= siblings.length - 1} onClick={() => onSwitchBranch(parentId, siblings[siblingIndex + 1], 1)}
              className={cn("p-0.5 rounded text-ink-secondary hover:text-ink-primary disabled:opacity-30 active:scale-95 duration-fast", PRESS_TRANSITION)}
              aria-label={t("chat.nextBranchAria")}>
              <ChevronRight className="h-3 w-3" />
            </button>
          </div>
        )}
      </div>

      {msg.role === "user" ? (
        <div className="flex justify-end">
          <div className={cn(
            "max-w-[88%] sm:max-w-[85%] rounded-2xl px-4 py-2.5 bg-sidebar-active border text-sm leading-relaxed text-ink-primary whitespace-pre-wrap",
            msg.mutedFromContext ? "border-dashed border-strong" : "border-transparent",
          )}>
            {msg.attachments.length > 0 && (
              <div className="flex flex-wrap gap-2 mb-2.5">
                {msg.attachments.map((att) => att.kind === "image" && att.dataUrlOrPath ? (
                  <img key={att.id} src={att.dataUrlOrPath} alt={att.name} className="h-24 w-24 object-cover rounded-lg border border-hairline" />
                ) : (
                  <Badge key={att.id} variant="neutral">{att.name}</Badge>
                ))}
              </div>
            )}
            {msg.content}
          </div>
        </div>
      ) : (
        <div className={cn("rounded-2xl px-1 py-1 text-[14px] leading-[1.72] text-ink-primary", msg.mutedFromContext && "pl-3 border-l-2 border-dashed border-strong")}>
          {isStreamingThis ? (
            <StreamingMessage
              messageId={msg.id}
              content={msg.content}
              reasoning={msg.reasoning}
              phase={harnessPhase}
              phaseDetail={phaseDetail}
              reasoningDurationMs={msg.reasoningDurationMs}
            />
          ) : (
            <>
              {Boolean(msg.reasoning) && (
                <ReasoningCard reasoning={msg.reasoning ?? ""} durationMs={msg.reasoningDurationMs} isStreaming={false} />
              )}
              <ToolExecutionList items={normalizedPersistedTools} />
              {extractedDelegates.cards.map((card) => (
                <DelegateCard key={card.id} result={card} conversationId={msg.conversationId} messageId={msg.id}
                  locatableMessageIds={locatableMessageIds} onPreviewArtifact={onPreviewArtifact} onLocateMessage={onLocateMessage} />
              ))}
              {msg.attachments.length > 0 && (
                <div className="my-2 flex flex-wrap gap-3" data-testid={`assistant-attachments-${msg.id}`}>
                  {msg.attachments.map((att) => att.kind === "image" && att.dataUrlOrPath ? (
                    <figure key={att.id} className="group relative overflow-hidden rounded-xl border border-hairline bg-surface">
                      <img src={att.dataUrlOrPath} alt={att.name} className="max-h-[420px] max-w-full rounded-xl object-contain" />
                      <a
                        href={att.dataUrlOrPath}
                        download={att.name}
                        className="absolute bottom-2 right-2 inline-flex items-center gap-1 rounded-md border border-hairline bg-canvas/90 px-2 py-1 text-[11px] font-medium text-ink-primary opacity-0 shadow-sm transition-opacity group-hover:opacity-100 focus-visible:opacity-100"
                      >
                        <Download className="h-3 w-3" />
                        <span>{t("chat.downloadImage")}</span>
                      </a>
                    </figure>
                  ) : (
                    <Badge key={att.id} variant="neutral">{att.name}</Badge>
                  ))}
                </div>
              )}
              {!msg.content && msg.attachments.length === 0 ? (
                <div className="py-1.5 text-[12.5px] text-ink-muted italic">
                  {t(referenceOnly ? "side.noReplyAtFork" : msg.botId ? "group.noMemberReply" : "chat.noResponse")}
                </div>
              ) : extractedDelegates.remainingText ? (
                <MarkdownMessage content={extractedDelegates.remainingText} messageId={msg.id} onPreviewArtifact={onPreviewArtifact} />
              ) : null}
            </>
          )}

          {interruptedRun && !isStreamingThis && (
            <div data-testid={`interrupted-run-banner-${msg.id}`} role="status" className="mt-3 flex flex-wrap items-center justify-between gap-2.5 rounded-xl border border-accent-warm/45 bg-[var(--accent-warm-soft)]/55 px-3.5 py-2.5 text-[12px]">
              <div className="space-y-1 min-w-0 flex-1">
                <div className="flex items-center gap-1.5 font-medium text-accent-warm">
                  <AlertTriangle className="h-3.5 w-3.5 shrink-0" /><span>{t("chat.runInterruptedNotice")}</span>
                </div>
                {interruptedRun.hadInProgressTool && interruptedRun.lastToolName && (
                  <div className="text-[11.5px] text-ink-secondary">{t("chat.runInterruptedToolUnknown", { tool: interruptedRun.lastToolName })}</div>
                )}
              </div>
              {!referenceOnly && onContinueInterruptedRun && (
                <button type="button" data-testid="continue-interrupted-run-btn" onClick={() => onContinueInterruptedRun(interruptedRun)}
                  className={cn("inline-flex items-center gap-1.5 h-7 px-3 rounded-lg bg-accent-warm text-white text-[12px] font-medium hover:opacity-90 active:scale-[0.98] duration-fast shrink-0", PRESS_TRANSITION)}>
                  <Play className="h-3 w-3" /><span>{t("chat.continueInterruptedRun")}</span>
                </button>
              )}
            </div>
          )}
        </div>
      )}

      <div className={cn("mt-2 flex flex-wrap items-center justify-between gap-2 text-[11px]", msg.role === "user" && "justify-end")}>
        <div className={cn(
          "flex items-center gap-0.5 transition-opacity duration-fast",
          msg.mutedFromContext ? "opacity-100" : "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 [@media(hover:none)]:opacity-100",
        )}>
          <CopyMessageButton messageId={msg.id} content={msg.content} />
          {canReplyStudio && (
            <Tooltip label={t("slides.fromReply")} side="top">
              <button type="button" aria-label={t("slides.fromReply")}
                onClick={() => onPreviewArtifact(replyDeckArtifact(msg, extractedDelegates.remainingText, t("slides.title")))}
                className={cn("inline-flex items-center h-6 px-2 rounded-md text-ink-secondary hover:text-ink-primary hover:bg-subtle duration-fast active:scale-[0.97]", PRESS_TRANSITION)}>
                <Presentation className="h-3 w-3" />
              </button>
            </Tooltip>
          )}
          {canReplyStudio && (
            <Tooltip label={t("narration.fromReply")} side="top">
              <button type="button" aria-label={t("narration.fromReply")}
                onClick={() => onPreviewArtifact(replyNarrationArtifact(msg, extractedDelegates.remainingText, t("narration.title")))}
                className={cn("inline-flex items-center h-6 px-2 rounded-md text-ink-secondary hover:text-ink-primary hover:bg-subtle duration-fast active:scale-[0.97]", PRESS_TRANSITION)}>
                <AudioLines className="h-3 w-3" />
              </button>
            </Tooltip>
          )}
          {!referenceOnly && msg.role === "assistant" && !msg.botId && (
            <button type="button" onClick={() => onRetryWithModel(msg.id)} className="inline-flex items-center gap-1 h-6 px-2 rounded-md text-[11px] text-ink-secondary hover:text-ink-primary hover:bg-subtle">
              <RefreshCw className="h-3 w-3" /><span>{t("common.retry")}</span>
            </button>
          )}
          {onForkFromMessage && (
            <Tooltip label={t("chat.forkTooltip")} side="top">
              <button type="button" onClick={() => onForkFromMessage(msg.id)}
                className={cn("inline-flex items-center gap-1 h-6 px-2 rounded-md text-[11px] text-ink-secondary hover:text-ink-primary hover:bg-subtle duration-fast active:scale-[0.97]", PRESS_TRANSITION)}>
                <GitBranch className="h-3 w-3" /><span>{t("chat.fork")}</span>
              </button>
            </Tooltip>
          )}
          {!referenceOnly && (
            <Tooltip label={t(msg.mutedFromContext ? "chat.restoreContext" : "chat.excludeContext")} side="top">
              <button type="button" onClick={() => onToggleMute(msg.id, !msg.mutedFromContext)}
                className={cn(
                  "inline-flex items-center gap-1 h-6 px-2 rounded-md text-[11px] duration-fast active:scale-[0.97]",
                  PRESS_TRANSITION,
                  msg.mutedFromContext ? "bg-[var(--accent-emerald-soft)] text-accent-emerald border border-accent-emerald/30" : "text-ink-secondary hover:text-ink-primary hover:bg-subtle",
                )}>
                {msg.mutedFromContext ? <><Eye className="h-3 w-3" /><span>{t("chat.includeInContext")}</span></> : <><EyeOff className="h-3 w-3" /><span>{t("chat.excludeFromContext")}</span></>}
              </button>
            </Tooltip>
          )}
          {!referenceOnly && isLeaf && !isStreamingThis && onDeleteMessage && (
            confirmDelete ? (
              <span className="inline-flex items-center gap-1 ml-0.5">
                <button
                  type="button"
                  data-testid={`message-delete-confirm-${msg.id}`}
                  onClick={() => { setConfirmDelete(false); void onDeleteMessage(msg.id); }}
                  className="inline-flex items-center h-6 px-2 rounded-md bg-[var(--accent-rose-soft)] text-[11px] font-medium text-accent-rose hover:opacity-90"
                >
                  {t("chat.confirmDeleteMessage")}
                </button>
                <button
                  type="button"
                  onClick={() => setConfirmDelete(false)}
                  className="inline-flex items-center h-6 px-1.5 rounded-md text-[11px] text-ink-muted hover:text-ink-primary hover:bg-subtle"
                >
                  {t("common.cancel")}
                </button>
              </span>
            ) : (
              <Tooltip label={t("chat.deleteMessage")} side="top">
                <button
                  type="button"
                  data-testid={`message-delete-trigger-${msg.id}`}
                  aria-label={t("chat.deleteMessage")}
                  onClick={() => setConfirmDelete(true)}
                  className={cn("inline-flex items-center gap-1 h-6 px-2 rounded-md text-[11px] text-ink-secondary hover:text-accent-rose hover:bg-[var(--accent-rose-soft)] duration-fast active:scale-[0.97]", PRESS_TRANSITION)}
                >
                  <Trash2 className="h-3 w-3" />
                </button>
              </Tooltip>
            )
          )}
        </div>

        {!referenceOnly && onReturnToParent && msg.role === "assistant" && !isStreamingThis && msg.content.trim() && (
          <button type="button" onClick={() => onReturnToParent(msg.content)}
            className="inline-flex h-7 shrink-0 items-center rounded-md px-2 text-[11px] font-medium text-accent-warm hover:bg-subtle">
            {t("side.sendToParent")}
          </button>
        )}

        {msg.role === "assistant" && msg.tokenUsage && (
          <div className="font-mono text-[10.5px] tabular-nums text-ink-muted flex items-center gap-1.5">
            <span>
              {t("chat.tokenUsage", {
                prompt: msg.tokenUsage.promptTokens === null ? "—" : formatTokens(msg.tokenUsage.promptTokens),
                completion: msg.tokenUsage.completionTokens === null ? "—" : formatTokens(msg.tokenUsage.completionTokens),
              })}
            </span>
            {msg.tokenUsage.cachedTokens != null && <span>{t("chat.cachedTokens", { count: formatTokens(msg.tokenUsage.cachedTokens) })}</span>}
            {msg.tokenUsage.reasoningTokens != null && <span>{t("chat.reasoningTokens", { count: formatTokens(msg.tokenUsage.reasoningTokens) })}</span>}
            {msg.tokenUsage.costUsd !== null && <span className="text-ink-secondary">· {formatUsd(msg.tokenUsage.costUsd, 5)}</span>}
            {msg.tokenUsage.totalTokens !== null && <span>{t("chat.reportedTotal", { count: formatTokens(msg.tokenUsage.totalTokens) })}</span>}
            {msg.model && <><span>·</span><span>{msg.model}</span></>}
          </div>
        )}
      </div>
    </article>
  );
});

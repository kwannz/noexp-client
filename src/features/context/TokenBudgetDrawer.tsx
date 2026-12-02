import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Archive,
  Check,
  Database,
  Eye,
  EyeOff,
  Layers,
  Loader2,
  RotateCcw,
  Sparkles,
} from "lucide-react";
import type {
  CompactionLevel,
  CompactionSegment,
  MessageNode,
  TokenBudget,
} from "@/core/bindings";
import { compactInstructions } from "@/core/compaction";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { cn, estimateTokens, formatTokens } from "@/ui/utils";
import { isImeComposing } from "@/ui/ime";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Badge, Button, Drawer } from "@/ui/primitives";
import {
  resolveBudgetWindowDisplay,
  compactionSegmentState,
  summarizeCompactionSegments,
} from "@/features/context/contextLogic";

interface TokenBudgetDrawerProps {
  open: boolean;
  onClose: () => void;
  conversationId?: string | null;
  budget: TokenBudget | null;
  activePath: MessageNode[];
  onToggleMute: (messageId: string, muted: boolean) => void;
  /** Compacts by hand with optional instructions, the same command as `/compact [instructions]`. */
  onCompactHistory: (instructions: string | null) => Promise<boolean>;
  onListCompactionSegments?: (
    conversationId: string,
  ) => Promise<CompactionSegment[]>;
  onRestoreCompactedSegment?: (segmentId: string) => Promise<boolean>;
}

const COMPACTION_LEVEL_KEY: Record<CompactionLevel, TranslationKey> = {
  summary: "budget.compactionLevel.summary",
};

export function TokenBudgetDrawer({
  open,
  onClose,
  conversationId = null,
  budget,
  activePath,
  onToggleMute,
  onCompactHistory,
  onListCompactionSegments,
  onRestoreCompactedSegment,
}: TokenBudgetDrawerProps) {
  const { t } = useI18n();
  const [compacting, setCompacting] = useState(false);
  const [instructions, setInstructions] = useState("");
  const [segments, setSegments] = useState<CompactionSegment[]>([]);
  const [loadingSegments, setLoadingSegments] = useState(false);
  const [restoringId, setRestoringId] = useState<string | null>(null);

  const refreshSegments = useCallback(async () => {
    if (!conversationId || !onListCompactionSegments) {
      setSegments([]);
      return;
    }
    setLoadingSegments(true);
    try {
      const list = await onListCompactionSegments(conversationId);
      setSegments(list);
    } finally {
      setLoadingSegments(false);
    }
  }, [conversationId, onListCompactionSegments]);

  useEffect(() => {
    if (!open) return;
    void refreshSegments();
  }, [open, conversationId, budget?.activeCompactionsCount, refreshSegments]);

  const supersededIds = useMemo(
    () => budget?.supersededCompactionIds ?? [],
    [budget?.supersededCompactionIds],
  );
  const compactionBreakdown = useMemo(
    () => summarizeCompactionSegments(segments, supersededIds),
    [segments, supersededIds],
  );
  const compactedSavedTokens =
    budget?.compactedSavedTokens ?? compactionBreakdown.totalSavedTokens;

  const budgetDisplay = resolveBudgetWindowDisplay(budget);
  // CTX-CACHE-01: the prompt cache figures of the conversation's last request.
  const lastRequestCache = budget?.lastRequestCache ?? null;
  const total = budgetDisplay.totalTokens;
  const pct = budgetDisplay.utilizationPct;

  const layers: Array<{
    key: string;
    label: string;
    tokens: number;
    color: string;
    dot: string;
    unmeasured?: boolean;
  }> = [
    {
      key: "system",
      label: t("budget.layer.system"),
      tokens: budget?.systemProtocolTokens ?? 0,
      unmeasured: budget !== null && !budgetDisplay.systemProtocolMeasured,
      color: "bg-accent-cool",
      dot: "bg-accent-cool",
    },
    {
      key: "rules",
      label: t("budget.layer.rules"),
      tokens: budget?.globalRulesTokens ?? 0,
      color: "bg-[#9E7DF0]",
      dot: "bg-[#9E7DF0]",
    },
    {
      key: "preset",
      label: t("budget.layer.preset"),
      tokens: budget?.skillTokens ?? 0,
      color: "bg-accent-warm",
      dot: "bg-accent-warm",
    },
    {
      key: "rag",
      label: t("budget.layer.rag"),
      tokens: budget?.ragTokens ?? 0,
      color: "bg-[#E58A54]",
      dot: "bg-[#E58A54]",
    },
    {
      key: "summary",
      label: t("budget.layer.summary"),
      tokens: budget?.summaryTokens ?? 0,
      color: "bg-[#4CB3C7]",
      dot: "bg-[#4CB3C7]",
    },
    {
      key: "history",
      label: t("budget.layer.history"),
      tokens: budget?.historyTokens ?? 0,
      color: "bg-accent-emerald",
      dot: "bg-accent-emerald",
    },
  ];

  const barDenom = Math.max(total, 1);

  const handleCompact = async () => {
    setCompacting(true);
    try {
      if (await onCompactHistory(compactInstructions(instructions))) setInstructions("");
      await refreshSegments();
    } finally {
      setCompacting(false);
    }
  };

  const handleRestoreSegment = async (segmentId: string) => {
    if (!onRestoreCompactedSegment || restoringId) return;
    setRestoringId(segmentId);
    try {
      const ok = await onRestoreCompactedSegment(segmentId);
      if (ok) {
        await refreshSegments();
      }
    } finally {
      setRestoringId(null);
    }
  };

  const savedOutputsCount = budget?.storedOutputsCount ?? 0;

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={t("budget.title")}
      subtitle={t("budget.subtitle")}
      widthClass="w-full sm:w-[450px]"
    >
      {/* Top Utilization Overview */}
      <div className="rounded-xl bg-elevated/75 border border-hairline p-4 space-y-3">
        <div className="flex items-baseline justify-between gap-2">
          <div>
            <div className="flex items-center gap-1.5 text-[11px] uppercase tracking-wider text-ink-muted">
              <span>{t("budget.activeContext")}</span>
              {budgetDisplay.isEstimated && (
                <Badge variant="warm" className="text-[9.5px] normal-case">
                  {t("budget.windowEstimated")}
                </Badge>
              )}
            </div>
            {budgetDisplay.available && budgetDisplay.windowTokens !== null ? (
              <div className="flex items-baseline gap-2 mt-1 flex-wrap">
                <span className="font-mono text-[22px] font-semibold tabular-nums text-ink-primary">
                  {formatTokens(total)}
                </span>
                <span className="font-mono text-[12px] tabular-nums text-ink-muted">
                  / {budgetDisplay.isEstimated ? "~" : ""}
                  {formatTokens(budgetDisplay.windowTokens)} tok
                </span>
                <span className="basis-full text-[11px] text-ink-muted">
                  {budgetDisplay.reportedTokens !== null
                    ? t("budget.totalReported", {
                        reported: formatTokens(budgetDisplay.reportedTokens),
                        trailing: formatTokens(budgetDisplay.trailingTokens),
                      })
                    : t("budget.totalEstimated")}
                </span>
                {budgetDisplay.reportedTokens === null && !budgetDisplay.systemProtocolMeasured && (
                  <span className="basis-full text-[11px] text-ink-muted">
                    {t("budget.totalExcludesSystem")}
                  </span>
                )}
              </div>
            ) : (
              <div className="mt-1 space-y-0.5">
                <div className="text-[13.5px] font-medium text-ink-secondary">
                  {t("budget.unavailable")}
                </div>
                <div className="text-[11px] text-ink-muted">
                  {t("budget.unavailableHint")}
                </div>
              </div>
            )}
          </div>
          {pct !== null ? (
            <Badge
              variant={pct >= 80 ? "danger" : pct >= 50 ? "warm" : "emerald"}
              className="font-mono text-[11.5px] tabular-nums px-2 py-1 shrink-0"
            >
              {pct.toFixed(1)}%
            </Badge>
          ) : (
            <Badge
              variant="neutral"
              className="font-mono text-[11px] tabular-nums px-2 py-1 shrink-0"
            >
              —
            </Badge>
          )}
        </div>

        {/* Layered Stacked Bar with spring animation */}
        <div className="h-2.5 w-full rounded-full bg-canvas overflow-hidden flex border border-hairline">
          {layers.map((layer) => {
            const widthPct =
              layer.tokens > 0
                ? Math.max(2, (layer.tokens / barDenom) * 100)
                : 0;
            return (
              <div
                key={layer.key}
                style={{ width: `${widthPct}%` }}
                className={cn(
                  layer.color,
                  "h-full transition-[width] duration-panel ease-spring",
                )}
                title={
                  layer.unmeasured
                    ? `${layer.label}: ${t("budget.layer.systemUnmeasured")}`
                    : `${layer.label}: ${formatTokens(layer.tokens)} tok`
                }
              />
            );
          })}
        </div>

        {/* Exact Tabular Breakdown */}
        <div className="space-y-1.5 pt-1">
          {layers.map((layer) => (
            <div
              key={layer.key}
              className="flex items-center justify-between text-[12px]"
            >
              <span className="flex items-center gap-2 text-ink-secondary">
                <span className={cn("h-2 w-2 rounded-full", layer.dot)} />
                {layer.label}
              </span>
              {layer.unmeasured ? (
                <span className="text-[11px] text-ink-muted">
                  {t("budget.layer.systemUnmeasured")}
                </span>
              ) : (
                <span className="font-mono tabular-nums text-ink-primary">
                  {formatTokens(layer.tokens)} tok
                </span>
              )}
            </div>
          ))}

          {lastRequestCache && (
            <div className="pt-2 mt-2 border-t border-hairline space-y-0.5 text-[11px] text-ink-muted">
              <div>
                {lastRequestCache.cachedTokens !== null && lastRequestCache.inputTokens !== null
                  ? t("budget.cacheLastRequest", {
                      cached: formatTokens(lastRequestCache.cachedTokens),
                      input: formatTokens(lastRequestCache.inputTokens),
                    })
                  : t("budget.cacheNotReported")}
              </div>
              {lastRequestCache.cacheKey === "rejected" && (
                <div className="text-accent-warm">{t("budget.cacheKeyRejected")}</div>
              )}
            </div>
          )}

          <div className="pt-2 mt-2 border-t border-hairline space-y-1.5 text-[12px]">
            <div className="flex items-center justify-between">
              <span className="flex items-center gap-1.5 text-accent-warm">
                <Archive className="h-3.5 w-3.5" />
                {t("budget.compactionSavedTotal")}
              </span>
              <span className="font-mono font-medium tabular-nums text-accent-warm">
                -{formatTokens(compactedSavedTokens)} tok
              </span>
            </div>
            <div className="flex items-center justify-between">
              <span className="flex items-center gap-1.5 text-accent-emerald">
                <Sparkles className="h-3.5 w-3.5" />
                {t("budget.savedByMuting")}
              </span>
              <span className="font-mono font-medium tabular-nums text-accent-emerald">
                -{formatTokens(budget?.mutedSavedTokens ?? 0)} tok
              </span>
            </div>
            <div className="flex items-center justify-between">
              <span className="flex items-center gap-1.5 text-accent-cool">
                <Database className="h-3.5 w-3.5" />
                {t("budget.savedOutputs")}
              </span>
              <span className="font-mono font-medium tabular-nums text-ink-primary">
                {savedOutputsCount === 1
                  ? t("budget.savedCountOne", { count: savedOutputsCount })
                  : t("budget.savedCountOther", { count: savedOutputsCount })}
              </span>
            </div>
          </div>
        </div>

        {/* Compact History Action */}
        <div className="pt-2 border-t border-hairline flex items-center justify-between gap-2">
          <span className="text-[11px] text-ink-muted">
            {t("budget.compactHint")}
          </span>
        </div>
        <div className="flex items-center gap-2">
          <input
            aria-label={t("budget.compactInstructions")}
            placeholder={t("budget.compactInstructions")}
            className="min-w-0 flex-1 rounded-md border border-hairline bg-canvas px-2 py-1.5 text-xs text-ink-primary"
            value={instructions}
            disabled={compacting}
            onChange={(event) => setInstructions(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== "Enter" || isImeComposing(event) || activePath.length === 0) return;
              event.preventDefault();
              void handleCompact();
            }}
          />
          <Button
            variant="outline"
            size="sm"
            disabled={compacting || activePath.length === 0}
            onClick={() => void handleCompact()}
          >
            {compacting ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin text-accent-warm" />
            ) : (
              <Archive className="h-3.5 w-3.5 text-accent-warm" />
            )}
            {t("budget.compactHistory")}
          </Button>
        </div>
      </div>

      {/* Compacted Segments List with 1-Click Restore (C-05) */}
      <div className="mt-5">
        <div className="flex items-center justify-between mb-2">
          <div className="flex items-center gap-1.5 text-[12px] font-medium text-ink-primary">
            <Archive className="h-3.5 w-3.5 text-accent-warm" />
            {t("budget.compactionSegments", { count: segments.length })}
          </div>
          {loadingSegments && (
            <Loader2 className="h-3.5 w-3.5 animate-spin text-ink-muted" />
          )}
        </div>

        {segments.length === 0 ? (
          <div className="rounded-xl bg-canvas border border-hairline px-3.5 py-3 text-[11.5px] text-ink-muted leading-relaxed">
            {t("budget.compactionEmpty")}
          </div>
        ) : (
          <div className="space-y-2">
            {segments.map((seg) => (
              <div
                key={seg.id}
                className={cn(
                  "rounded-xl border p-3 space-y-2 transition-colors",
                  seg.restored
                    ? "bg-canvas border-hairline opacity-70"
                    : "bg-elevated/65 border-hairline",
                )}
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5 flex-wrap min-w-0">
                    <Badge variant="warm" className="text-[10px]">
                      {t(COMPACTION_LEVEL_KEY[seg.level])}
                    </Badge>
                    <span className="font-mono text-[10.5px] tabular-nums text-ink-muted">
                      {t("budget.compactionMessages", {
                        count: seg.messageCount,
                      })}
                    </span>
                  </div>
                  <span className="font-mono text-[11px] font-medium tabular-nums text-accent-emerald shrink-0">
                    -{formatTokens(seg.savedTokens)} tok
                  </span>
                </div>

                {seg.summaryText && (
                  <p className="text-[11.5px] leading-relaxed text-ink-secondary line-clamp-3 whitespace-pre-wrap">
                    {seg.summaryText}
                  </p>
                )}

                <div className="flex items-center justify-end">
                  {compactionSegmentState(seg, supersededIds) ===
                  "superseded" ? (
                    <Badge
                      variant="neutral"
                      className="text-[10px]"
                      title={t("budget.compactionSupersededHint")}
                    >
                      <Layers className="h-3 w-3" />
                      {t("budget.compactionSuperseded")}
                    </Badge>
                  ) : seg.restored ? (
                    <Badge variant="emerald" className="text-[10px]">
                      <Check className="h-3 w-3" />
                      {t("budget.compactionRestored")}
                    </Badge>
                  ) : (
                    <Button
                      variant="outline"
                      size="xs"
                      disabled={
                        !onRestoreCompactedSegment || restoringId === seg.id
                      }
                      onClick={() => void handleRestoreSegment(seg.id)}
                    >
                      {restoringId === seg.id ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : (
                        <RotateCcw className="h-3 w-3" />
                      )}
                      {restoringId === seg.id
                        ? t("budget.compactionRestoring")
                        : t("budget.compactionRestore")}
                    </Button>
                  )}
                </div>
              </div>
            ))}
          </div>
        )}
      </div>

      {/* Interactive Turn Context Exclusion Controls (separate from automatic compaction) */}
      <div className="mt-5">
        <div className="flex items-center justify-between mb-1">
          <div className="flex items-center gap-1.5 text-[12px] font-medium text-ink-primary">
            <Layers className="h-3.5 w-3.5 text-accent-warm" />
            {t("budget.activeTurns", { count: activePath.length })}
          </div>
          <span className="text-[11px] text-ink-muted">
            {t("budget.uncheckHint")}
          </span>
        </div>
        <p className="mb-2.5 text-[11px] text-ink-muted">
          {t("budget.manualExclusionsHint")}
        </p>

        {activePath.length === 0 ? (
          <div className="rounded-xl bg-canvas border border-hairline py-8 text-center text-[12px] text-ink-muted">
            {t("budget.noMessages")}
          </div>
        ) : (
          <div className="space-y-2">
            {activePath.map((msg, idx) => {
              const est =
                msg.tokenCount > 0
                  ? msg.tokenCount
                  : estimateTokens(msg.content) +
                    4 +
                    (msg.attachments.length > 0 ? msg.attachments.length * 256 : 0);
              const included = !msg.mutedFromContext;
              return (
                <label
                  key={msg.id}
                  className={cn(
                    "flex items-start gap-3 p-3 rounded-xl border cursor-pointer duration-base",
                    PRESS_TRANSITION,
                    included
                      ? "bg-elevated/70 border-hairline hover:border-strong"
                      : "bg-canvas border-hairline opacity-60 hover:opacity-85",
                  )}
                >
                  <input
                    type="checkbox"
                    checked={included}
                    onChange={(e) => onToggleMute(msg.id, !e.target.checked)}
                    className="mt-0.5 h-4 w-4 rounded border-strong bg-canvas accent-[var(--accent-warm)] cursor-pointer"
                  />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex items-center gap-1.5">
                        <span className="font-mono text-[10.5px] tabular-nums text-ink-muted">
                          #{idx + 1}
                        </span>
                        <Badge
                          variant={msg.role === "user" ? "cool" : "warm"}
                          className="uppercase text-[9.5px]"
                        >
                          {msg.role === "user"
                            ? t("budget.roleUser")
                            : msg.role === "assistant"
                              ? t("budget.roleAssistant")
                              : msg.role}
                        </Badge>
                        {msg.mutedFromContext ? (
                          <span className="inline-flex items-center gap-1 text-[10.5px] text-ink-muted">
                            <EyeOff className="h-3 w-3" /> {t("budget.muted")}
                          </span>
                        ) : (
                          <span className="inline-flex items-center gap-1 text-[10.5px] text-accent-emerald">
                            <Eye className="h-3 w-3" /> {t("budget.included")}
                          </span>
                        )}
                      </div>
                      <span className="font-mono text-[11px] tabular-nums text-ink-secondary shrink-0">
                        ~{formatTokens(est)} tok
                      </span>
                    </div>
                    <p className="mt-1 text-[12px] text-ink-secondary line-clamp-2 leading-relaxed">
                      {msg.content || t("common.empty")}
                    </p>
                  </div>
                </label>
              );
            })}
          </div>
        )}
      </div>
    </Drawer>
  );
}

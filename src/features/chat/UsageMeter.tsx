/**
 * 职责：输入框右侧网关实报上下文占用率与压缩阈值仪表弹层。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `./usageMetrics` 与 `@/ui/primitives`。
 * 核心不变量/约束：所有数值严格来自真实网关上报载荷，未知指标明示 `unknown` 绝不猜测。
 */
import { useRef, useState } from "react";
import { Gauge } from "lucide-react";
import type { RunUsagePayload } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { useDismissPopover } from "@/ui/primitives";
import { cn, formatContextWindow, formatTokens } from "@/ui/utils";
import { computeUsageMeterMetrics } from "@/features/chat/usageMetrics";

function StatRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-center justify-between">
      <span className="text-ink-muted">{label}</span>
      <span className="font-mono tabular-nums text-ink-primary">{value}</span>
    </div>
  );
}

export function UsageMeter({ usage }: { usage: RunUsagePayload | null }) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);
  useDismissPopover(open, () => setOpen(false), wrapRef);

  const metrics = computeUsageMeterMetrics(usage);
  const unknownLabel = t("common.unknown");
  const barColor = metrics.tone === "critical" ? "bg-accent-rose" : metrics.tone === "normal" ? "bg-accent-emerald" : "bg-ink-muted/30";
  const textColor = metrics.tone === "critical" ? "text-accent-rose" : metrics.tone === "normal" ? "text-ink-secondary" : "text-ink-muted";
  const fmt = (val: number | null): string => (val === null ? unknownLabel : formatTokens(val));

  return (
    <div ref={wrapRef} className="relative" data-testid="composer-usage-meter">
      <button type="button" onClick={() => setOpen((v) => !v)} aria-expanded={open} aria-label={t("usage.meterAria")}
        className={cn(
          "inline-flex items-center gap-1.5 h-7 px-2 rounded-lg border text-[11px] transition-colors",
          open ? "bg-elevated border-strong text-ink-primary" : "bg-elevated/60 hover:bg-subtle border-hairline text-ink-secondary",
        )}>
        <Gauge className={cn("h-3 w-3 shrink-0", textColor)} />
        <span className="relative w-12 sm:w-14 h-1.5 rounded-full bg-subtle overflow-hidden shrink-0" aria-hidden="true">
          <span className={cn("block h-full rounded-full transition-[width] duration-base", barColor)} style={{ width: `${metrics.fillPct}%` }} />
          {metrics.compactionThresholdPct !== null && (
            <span data-testid="usage-meter-threshold-mark" className="absolute top-0 bottom-0 w-px bg-accent-rose/85" style={{ left: `${metrics.compactionThresholdPct}%` }} />
          )}
        </span>
        <span data-testid="usage-meter-label" className={cn("font-mono tabular-nums text-[10.5px]", textColor)}>
          {metrics.ratioPct === null ? unknownLabel : `${Math.round(metrics.ratioPct)}%`}
        </span>
      </button>

      {open && (
        <div role="dialog" aria-label={t("usage.popoverTitle")} data-testid="usage-meter-popover"
          className="absolute right-0 bottom-full mb-2 z-50 w-[264px] rounded-xl bg-surface border border-strong shadow-popover p-3 space-y-2.5 text-[11.5px] animate-surface-enter">
          <div className="flex items-center justify-between border-b border-hairline pb-1.5">
            <span className="font-medium text-ink-primary">{t("usage.popoverTitle")}</span>
            <span className="font-mono text-[10px] text-ink-muted">{t("usage.gatewaySourceTag")}</span>
          </div>
          <div className="space-y-1.5">
            <StatRow label={t("usage.contextOccupied")} value={
              metrics.contextTokens === null ? unknownLabel
                : metrics.contextWindow !== null ? `${formatTokens(metrics.contextTokens)} / ${formatContextWindow(metrics.contextWindow)}` : formatTokens(metrics.contextTokens)
            } />
            <StatRow label={t("usage.lastInput")} value={fmt(metrics.inputTokens)} />
            <StatRow label={t("usage.lastOutput")} value={fmt(metrics.outputTokens)} />
          </div>
          <div className="border-t border-hairline pt-2 space-y-1.5">
            <div className="text-[10.5px] uppercase tracking-wider text-ink-muted font-medium">{t("usage.conversationTotalsTitle")}</div>
            <StatRow label={t("usage.totalInput")} value={fmt(metrics.conversationInputTokens)} />
            <StatRow label={t("usage.totalOutput")} value={fmt(metrics.conversationOutputTokens)} />
          </div>
          {metrics.contextWindow !== null && (
            <div className="border-t border-hairline pt-1.5 flex items-center justify-between text-[10px] text-ink-muted">
              <span>{t("usage.thresholdLegend")}</span>
              <span className="font-mono tabular-nums">
                {metrics.compactionThreshold === null ? t("usage.compactionOff") : `${formatTokens(metrics.compactionThreshold)} (${Math.round(metrics.compactionThresholdPct ?? 0)}%)`}
              </span>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

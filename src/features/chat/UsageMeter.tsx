import { useEffect, useRef, useState } from "react";
import type { RunUsagePayload } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { cn, formatContextWindow, formatTokens } from "@/ui/utils";
import { computeUsageMeterMetrics } from "@/features/chat/usageMetrics";

interface UsageMeterProps {
  usage: RunUsagePayload | null;
}

const RING_RADIUS = 6.5;
const RING_CIRCUMFERENCE = 2 * Math.PI * RING_RADIUS;

export function UsageMeter({ usage }: UsageMeterProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDocDown = (e: MouseEvent) => {
      if (wrapRef.current && e.target instanceof Node && !wrapRef.current.contains(e.target)) {
        setOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !isImeComposing(e)) {
        e.stopPropagation();
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocDown);
    window.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onDocDown);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  const metrics = computeUsageMeterMetrics(usage);
  const hasAnyReportedMetric =
    metrics.ratioPct !== null ||
    metrics.contextTokens !== null ||
    metrics.inputTokens !== null ||
    metrics.outputTokens !== null ||
    metrics.conversationInputTokens !== null ||
    metrics.conversationOutputTokens !== null;
  if (!hasAnyReportedMetric) return null;

  const unknownLabel = t("usage.unknown");

  const strokeColor =
    metrics.tone === "critical"
      ? "stroke-accent-rose"
      : metrics.tone === "normal"
        ? "stroke-accent-emerald"
        : "stroke-ink-muted";

  const barColor =
    metrics.tone === "critical"
      ? "bg-accent-rose"
      : metrics.tone === "normal"
        ? "bg-accent-emerald"
        : "bg-ink-muted/30";

  const textColor =
    metrics.tone === "critical"
      ? "text-accent-rose"
      : metrics.tone === "normal"
        ? "text-ink-secondary"
        : "text-ink-muted";

  const formatNullableCount = (val: number | null): string =>
    val === null ? unknownLabel : formatTokens(val);

  const ringOffset = RING_CIRCUMFERENCE * (1 - metrics.fillPct / 100);
  const thresholdAngle =
    metrics.compactionThresholdPct !== null
      ? (metrics.compactionThresholdPct / 100) * 360 - 90
      : null;

  return (
    <div ref={wrapRef} className="relative" data-testid="composer-usage-meter">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        aria-label={t("usage.meterAria")}
        className={cn(
          "inline-flex items-center gap-1 h-7 px-1.5 rounded-full text-[11px] transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
          open
            ? "bg-elevated text-ink-primary"
            : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
        )}
      >
        <svg
          className="h-4 w-4 shrink-0"
          viewBox="0 0 18 18"
          aria-hidden="true"
        >
          <circle
            cx="9"
            cy="9"
            r={RING_RADIUS}
            fill="none"
            className="stroke-hairline"
            strokeWidth="2"
          />
          <circle
            cx="9"
            cy="9"
            r={RING_RADIUS}
            fill="none"
            className={cn("transition-[stroke-dashoffset] duration-base", strokeColor)}
            strokeWidth="2"
            strokeDasharray={RING_CIRCUMFERENCE.toFixed(2)}
            strokeDashoffset={ringOffset.toFixed(2)}
            strokeLinecap="round"
            transform="rotate(-90 9 9)"
          />
          {thresholdAngle !== null && metrics.compactionThresholdPct !== null && (
            <line
              data-testid="usage-meter-threshold-mark"
              data-threshold-pct={metrics.compactionThresholdPct}
              x1="14.5"
              y1="9"
              x2="17"
              y2="9"
              className="stroke-accent-rose"
              strokeWidth="1.4"
              strokeLinecap="round"
              transform={`rotate(${thresholdAngle.toFixed(1)} 9 9)`}
            />
          )}
        </svg>
        <span
          data-testid="usage-meter-label"
          className={cn("font-mono tabular-nums text-[11px]", textColor)}
        >
          {metrics.ratioPct === null
            ? unknownLabel
            : `${Math.round(metrics.ratioPct)}%`}
        </span>
      </button>

      {open && (
        <div
          role="dialog"
          aria-label={t("usage.popoverTitle")}
          data-testid="usage-meter-popover"
          className="absolute right-0 bottom-full mb-2 z-50 w-[264px] rounded-xl bg-surface border border-strong shadow-popover p-3 space-y-2.5 text-[11.5px] animate-surface-enter"
        >
          <div className="flex items-center justify-between border-b border-hairline pb-1.5">
            <span className="font-medium text-ink-primary">
              {t("usage.popoverTitle")}
            </span>
            <span className="font-mono text-[10px] text-ink-muted">
              {t("usage.gatewaySourceTag")}
            </span>
          </div>

          <div
            className="relative h-1.5 w-full rounded-full bg-subtle overflow-hidden"
            aria-hidden="true"
          >
            <span
              className={cn("block h-full rounded-full transition-[width] duration-base", barColor)}
              style={{ width: `${metrics.fillPct}%` }}
            />
            {metrics.compactionThresholdPct !== null && (
              <span
                className="absolute top-0 bottom-0 w-px bg-accent-rose/85"
                style={{ left: `${metrics.compactionThresholdPct}%` }}
              />
            )}
          </div>

          <div className="space-y-1.5">
            <div className="flex items-center justify-between">
              <span className="text-ink-muted">{t("usage.contextOccupied")}</span>
              <span className="font-mono tabular-nums text-ink-primary">
                {metrics.contextTokens === null
                  ? unknownLabel
                  : metrics.contextWindow !== null
                    ? `${formatTokens(metrics.contextTokens)} / ${formatContextWindow(metrics.contextWindow)}`
                    : formatTokens(metrics.contextTokens)}
              </span>
            </div>
            <div className="flex items-center justify-between">
              <span className="text-ink-muted">{t("usage.lastInput")}</span>
              <span className="font-mono tabular-nums text-ink-primary">
                {formatNullableCount(metrics.inputTokens)}
              </span>
            </div>
            <div className="flex items-center justify-between">
              <span className="text-ink-muted">{t("usage.lastOutput")}</span>
              <span className="font-mono tabular-nums text-ink-primary">
                {formatNullableCount(metrics.outputTokens)}
              </span>
            </div>
          </div>

          <div className="border-t border-hairline pt-2 space-y-1.5">
            <div className="text-[10.5px] uppercase tracking-wider text-ink-muted font-medium">
              {t("usage.conversationTotalsTitle")}
            </div>
            <div className="flex items-center justify-between">
              <span className="text-ink-muted">{t("usage.totalInput")}</span>
              <span className="font-mono tabular-nums text-ink-primary">
                {formatNullableCount(metrics.conversationInputTokens)}
              </span>
            </div>
            <div className="flex items-center justify-between">
              <span className="text-ink-muted">{t("usage.totalOutput")}</span>
              <span className="font-mono tabular-nums text-ink-primary">
                {formatNullableCount(metrics.conversationOutputTokens)}
              </span>
            </div>
          </div>

          {metrics.contextWindow !== null && (
            <div className="border-t border-hairline pt-1.5 flex items-center justify-between text-[10px] text-ink-muted">
              <span>{t("usage.thresholdLegend")}</span>
              <span className="font-mono tabular-nums">
                {metrics.compactionThreshold === null
                  ? t("usage.compactionOff")
                  : `${formatTokens(metrics.compactionThreshold)} (${Math.round(metrics.compactionThresholdPct ?? 0)}%)`}
              </span>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

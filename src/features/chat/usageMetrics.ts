import type { RunUsagePayload } from "@/core/bindings";

export interface UsageMeterMetrics {
  ratioPct: number | null;
  fillPct: number;
  /** `critical` once the context is past the run's compaction threshold. */
  tone: "unknown" | "normal" | "critical";
  inputTokens: number | null;
  outputTokens: number | null;
  contextTokens: number | null;
  contextWindow: number | null;
  /** The size above which the run's model compacts on its own; `null` when off or unknown. */
  compactionThreshold: number | null;
  compactionThresholdPct: number | null;
  conversationInputTokens: number | null;
  conversationOutputTokens: number | null;
}

const countOrNull = (value: number | null | undefined): number | null =>
  typeof value === "number" ? value : null;

/**
 * Pure R7 usage meter view-model builder.
 * Strictly preserves `null` when gateway omits usage — zero estimation fallback. The threshold
 * is the one the backend compacts at (CTX-TRIG-01), never a fixed percentage.
 */
export function computeUsageMeterMetrics(
  usage: RunUsagePayload | null,
): UsageMeterMetrics {
  const inputTokens = countOrNull(usage?.inputTokens);
  const outputTokens = countOrNull(usage?.outputTokens);
  const contextTokens = countOrNull(usage?.contextTokens);
  const contextWindow =
    typeof usage?.contextWindow === "number" && usage.contextWindow > 0
      ? usage.contextWindow
      : null;
  const compactionThreshold =
    contextWindow === null ? null : countOrNull(usage?.compactionThreshold);
  const compactionThresholdPct =
    compactionThreshold === null || contextWindow === null
      ? null
      : (compactionThreshold / contextWindow) * 100;
  const base = {
    inputTokens,
    outputTokens,
    contextTokens,
    contextWindow,
    compactionThreshold,
    compactionThresholdPct,
    conversationInputTokens: countOrNull(usage?.conversationInputTokens),
    conversationOutputTokens: countOrNull(usage?.conversationOutputTokens),
  };

  if (contextTokens === null || contextWindow === null) {
    return { ...base, ratioPct: null, fillPct: 0, tone: "unknown" };
  }

  const rawPct = (contextTokens / contextWindow) * 100;
  return {
    ...base,
    ratioPct: Math.round(rawPct * 10) / 10,
    fillPct: Math.min(100, Math.max(0, rawPct)),
    tone:
      compactionThreshold !== null && contextTokens > compactionThreshold
        ? "critical"
        : "normal",
  };
}

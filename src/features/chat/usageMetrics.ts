import type { RunUsagePayload } from "@/core/bindings";

export const COMPACTION_WARN_THRESHOLD_PCT = 60;
export const COMPACTION_CRITICAL_THRESHOLD_PCT = 80;

export interface UsageMeterMetrics {
  ratioPct: number | null;
  fillPct: number;
  tone: "unknown" | "normal" | "warn" | "critical";
  inputTokens: number | null;
  outputTokens: number | null;
  contextTokens: number | null;
  contextWindow: number | null;
  conversationInputTokens: number | null;
  conversationOutputTokens: number | null;
}

/**
 * Pure R7 usage meter view-model builder.
 * Strictly preserves `null` when gateway omits usage — zero estimation fallback.
 */
export function computeUsageMeterMetrics(
  usage: RunUsagePayload | null,
): UsageMeterMetrics {
  if (!usage) {
    return {
      ratioPct: null,
      fillPct: 0,
      tone: "unknown",
      inputTokens: null,
      outputTokens: null,
      contextTokens: null,
      contextWindow: null,
      conversationInputTokens: null,
      conversationOutputTokens: null,
    };
  }
  const inputTokens =
    typeof usage.inputTokens === "number" ? usage.inputTokens : null;
  const outputTokens =
    typeof usage.outputTokens === "number" ? usage.outputTokens : null;
  const contextTokens =
    typeof usage.contextTokens === "number" ? usage.contextTokens : null;
  const contextWindow =
    typeof usage.contextWindow === "number" && usage.contextWindow > 0
      ? usage.contextWindow
      : null;
  const conversationInputTokens =
    typeof usage.conversationInputTokens === "number"
      ? usage.conversationInputTokens
      : null;
  const conversationOutputTokens =
    typeof usage.conversationOutputTokens === "number"
      ? usage.conversationOutputTokens
      : null;

  if (contextTokens === null || contextWindow === null) {
    return {
      ratioPct: null,
      fillPct: 0,
      tone: "unknown",
      inputTokens,
      outputTokens,
      contextTokens,
      contextWindow,
      conversationInputTokens,
      conversationOutputTokens,
    };
  }

  const rawPct = (contextTokens / contextWindow) * 100;
  const ratioPct = Math.round(rawPct * 10) / 10;
  const fillPct = Math.min(100, Math.max(0, rawPct));
  const tone =
    rawPct >= COMPACTION_CRITICAL_THRESHOLD_PCT
      ? "critical"
      : rawPct >= COMPACTION_WARN_THRESHOLD_PCT
        ? "warn"
        : "normal";

  return {
    ratioPct,
    fillPct,
    tone,
    inputTokens,
    outputTokens,
    contextTokens,
    contextWindow,
    conversationInputTokens,
    conversationOutputTokens,
  };
}

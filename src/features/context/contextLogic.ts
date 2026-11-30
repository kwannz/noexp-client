import type {
  CompactionLevel,
  CompactionSegment,
  TokenBudget,
} from "@/core/bindings";

export interface BudgetWindowDisplay {
  available: boolean;
  totalTokens: number;
  windowTokens: number | null;
  utilizationPct: number | null;
  isEstimated: boolean;
  calibrationLabel: string | null;
}

/**
 * Resolves context budget header display honestly without fabricating a
 * hardcoded 200,000 token window when budget data is unavailable (C-01).
 */
export function resolveBudgetWindowDisplay(
  budget: Pick<
    TokenBudget,
    | "totalContextTokens"
    | "contextWindow"
    | "utilizationPct"
    | "windowIsEstimated"
    | "calibrationFactor"
  > | null,
): BudgetWindowDisplay {
  if (!budget || !Number.isFinite(budget.contextWindow) || budget.contextWindow <= 0) {
    return {
      available: false,
      totalTokens: budget?.totalContextTokens ?? 0,
      windowTokens: null,
      utilizationPct: null,
      isEstimated: false,
      calibrationLabel: null,
    };
  }
  const cal =
    Number.isFinite(budget.calibrationFactor) &&
    budget.calibrationFactor > 0 &&
    Math.abs(budget.calibrationFactor - 1) >= 0.01
      ? budget.calibrationFactor.toFixed(2)
      : null;

  return {
    available: true,
    totalTokens: budget.totalContextTokens,
    windowTokens: budget.contextWindow,
    utilizationPct: Number.isFinite(budget.utilizationPct)
      ? budget.utilizationPct
      : 0,
    isEstimated: Boolean(budget.windowIsEstimated),
    calibrationLabel: cal,
  };
}

export interface CompactionBreakdown {
  totalSavedTokens: number;
  activeSegmentsCount: number;
  restoredSegmentsCount: number;
  savedByLevel: Record<CompactionLevel, number>;
}

/**
 * Summarizes automatic compaction savings per level across non-restored
 * CompactionSegment records (C-05), separate from manually excluded messages.
 */
export function summarizeCompactionSegments(
  segments: ReadonlyArray<CompactionSegment>,
): CompactionBreakdown {
  const savedByLevel: Record<CompactionLevel, number> = {
    tool_output_trim: 0,
    segment_summary: 0,
    deep_summary: 0,
  };
  let totalSavedTokens = 0;
  let activeSegmentsCount = 0;
  let restoredSegmentsCount = 0;

  for (const seg of segments) {
    if (seg.restored) {
      restoredSegmentsCount += 1;
      continue;
    }
    activeSegmentsCount += 1;
    const saved = Math.max(0, Number.isFinite(seg.savedTokens) ? seg.savedTokens : 0);
    totalSavedTokens += saved;
    savedByLevel[seg.level] = (savedByLevel[seg.level] ?? 0) + saved;
  }

  return {
    totalSavedTokens,
    activeSegmentsCount,
    restoredSegmentsCount,
    savedByLevel,
  };
}

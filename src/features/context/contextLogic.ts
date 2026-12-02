import type {
  CompactionSegment,
  TokenBudget,
} from "@/core/bindings";

export interface BudgetWindowDisplay {
  available: boolean;
  totalTokens: number;
  windowTokens: number | null;
  utilizationPct: number | null;
  isEstimated: boolean;
  /**
   * Tokens the gateway reported for the last reply still valid for this context, or null when
   * the total is an estimate of the whole path (CTX-ACCT-01).
   */
  reportedTokens: number | null;
  /** Estimated tokens of the messages after that reply. */
  trailingTokens: number;
  /**
   * False when the budget comes from stored state only: the system protocol is compiled
   * per turn and only measured when a message is sent, so a 0 there means "not measured"
   * and the total excludes it (GOV-045).
   */
  systemProtocolMeasured: boolean;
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
    | "reportedContextTokens"
    | "trailingEstimateTokens"
    | "systemProtocolTokens"
  > | null,
): BudgetWindowDisplay {
  if (!budget || !Number.isFinite(budget.contextWindow) || budget.contextWindow <= 0) {
    return {
      available: false,
      totalTokens: budget?.totalContextTokens ?? 0,
      windowTokens: null,
      utilizationPct: null,
      isEstimated: false,
      reportedTokens: null,
      trailingTokens: 0,
      systemProtocolMeasured: (budget?.systemProtocolTokens ?? 0) > 0,
    };
  }
  const reported = budget.reportedContextTokens ?? null;

  return {
    available: true,
    totalTokens: budget.totalContextTokens,
    windowTokens: budget.contextWindow,
    utilizationPct: Number.isFinite(budget.utilizationPct)
      ? budget.utilizationPct
      : 0,
    isEstimated: Boolean(budget.windowIsEstimated),
    reportedTokens: reported,
    trailingTokens: reported === null ? 0 : budget.trailingEstimateTokens,
    systemProtocolMeasured: budget.systemProtocolTokens > 0,
  };
}

export interface CompactionBreakdown {
  totalSavedTokens: number;
  activeSegmentsCount: number;
  restoredSegmentsCount: number;
}

/**
 * Summarizes automatic compaction savings across non-restored
 * CompactionSegment records (C-05), separate from manually excluded messages.
 */
export function summarizeCompactionSegments(
  segments: ReadonlyArray<CompactionSegment>,
): CompactionBreakdown {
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
  }

  return {
    totalSavedTokens,
    activeSegmentsCount,
    restoredSegmentsCount,
  };
}

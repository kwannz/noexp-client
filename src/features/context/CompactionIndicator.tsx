import { Archive, Square } from "lucide-react";
import type { CompactionStartPayload } from "@/core/bindings";
import { isCancellableCompaction, selectCompactions, useCompactionStore } from "@/core/compaction";
import { useI18n } from "@/core/i18n";
import { Button } from "@/ui/primitives";

interface CompactionBannerProps {
  compaction: CompactionStartPayload;
  /** Shown only when this compaction can be stopped on its own. */
  onStop?: () => void;
}

/** A compaction running in the conversation (CTX-UX-01), and why, with its stop control. */
function CompactionBanner({ compaction, onStop }: CompactionBannerProps) {
  const { t } = useI18n();
  return (
    <div
      role="status"
      aria-live="polite"
      data-testid="compaction-indicator"
      className="mb-2 flex items-center gap-2 rounded-[8px] border border-hairline bg-elevated px-3 py-1.5 text-xs text-ink-primary"
    >
      <Archive className="h-3.5 w-3.5 text-accent-warm motion-safe:animate-pulse" aria-hidden />
      <span className="flex-1">
        {compaction.reason === "manual"
          ? t("budget.compactionRunning.manual")
          : compaction.reason === "overflow"
            ? compaction.willRetry
              ? t("budget.compactionRunning.overflow")
              : t("budget.compactionRunning.overflowAfterRun")
            : t("budget.compactionRunning.threshold")}
      </span>
      {onStop && (
        <Button size="sm" variant="outline" onClick={onStop}>
          <Square className="h-3 w-3" aria-hidden />
          {t("budget.compactionStop")}
        </Button>
      )}
    </div>
  );
}

/**
 * Shows the banner while `conversationId` is being compacted, from the compaction events: the
 * latest compaction's reason, and the stop control while any of them can be stopped on its own.
 */
export function CompactionIndicator({
  conversationId,
  activeRunId,
  onStop,
}: {
  conversationId: string | null;
  activeRunId: string | null;
  onStop: (conversationId: string) => void;
}) {
  const running = useCompactionStore(selectCompactions(conversationId));
  const latest = running[running.length - 1];
  if (!latest) return null;
  return (
    <CompactionBanner
      compaction={latest}
      onStop={
        running.some((compaction) => isCancellableCompaction(compaction, activeRunId))
          ? () => onStop(latest.conversationId)
          : undefined
      }
    />
  );
}

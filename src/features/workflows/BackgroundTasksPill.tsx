import { useEffect } from "react";
import { Activity, Loader2 } from "lucide-react";
import { useI18n } from "@/core/i18n";
import { Tooltip } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import {
  partitionBackgroundTasks,
  useWorkflowStore,
} from "@/features/workflows/store";

export interface BackgroundTasksPillProps {
  onClick: () => void;
  active?: boolean;
  className?: string;
}

export function BackgroundTasksPill({
  onClick,
  active = false,
  className,
}: BackgroundTasksPillProps) {
  const { t: tr } = useI18n();
  const tasks = useWorkflowStore((s) => s.tasks);
  const refreshTasks = useWorkflowStore((s) => s.refreshTasks);
  const subscribeBackgroundTasks = useWorkflowStore(
    (s) => s.subscribeBackgroundTasks,
  );

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void refreshTasks();
    void subscribeBackgroundTasks().then((fn) => {
      if (disposed) {
        fn();
      } else {
        unlisten = fn;
      }
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [refreshTasks, subscribeBackgroundTasks]);

  const { active: activeTasks } = partitionBackgroundTasks(tasks);
  const count = activeTasks.length;
  const primaryTitle = activeTasks[0]?.title ?? null;

  return (
    <Tooltip label={tr("bg.pillTooltip")} side="bottom" align="end">
      <button
        type="button"
        data-testid="background-tasks-pill"
        aria-pressed={active}
        onClick={onClick}
        className={cn(
          "inline-flex items-center gap-1.5 h-7 px-2 rounded-[6px] border text-[11px] font-medium whitespace-nowrap shrink-0 transition-all duration-[150ms] active:scale-[0.97] max-w-[120px] 2xl:max-w-[200px]",
          count > 0
            ? "border-accent-cool/40 bg-[var(--accent-cool-soft)] text-accent-cool hover:border-accent-cool/70"
            : active
              ? "border-strong bg-elevated text-ink-primary"
              : "border-hairline bg-surface/80 text-ink-secondary hover:text-ink-primary hover:border-strong",
          className,
        )}
      >
        {count > 0 ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" />
        ) : (
          <Activity className="h-3.5 w-3.5 shrink-0" />
        )}

        <span className="shrink-0 whitespace-nowrap">
          {count > 0 ? tr("bg.pillRunning", { count }) : tr("bg.pillIdle")}
        </span>

        {primaryTitle && (
          <span className="hidden 2xl:inline truncate text-[10.5px] opacity-80">
            · {primaryTitle}
          </span>
        )}

        {count > 0 && (
          <span
            aria-hidden="true"
            className="h-1.5 w-1.5 rounded-full bg-accent-cool animate-pulse shrink-0"
          />
        )}
      </button>
    </Tooltip>
  );
}

/**
 * 职责：顶部导航栏统一的后台任务与任务中枢状态胶囊按钮（空闲时为紧凑图标，运行中展开实时计数与脉冲点）。
 * 边界与依赖：依赖 `./store`、`@/core/i18n` 与 `@/ui/primitives`，零跨 `features/` 依赖。
 * 核心不变量/约束：挂载时自动拉取并订阅 `background:task_updated` 事件流，卸载时严格释放监听防止竞态泄漏。
 */
import { useEffect } from "react";
import { ListTodo, Loader2 } from "lucide-react";
import { useI18n } from "@/core/i18n";
import { Tooltip } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { partitionBackgroundJobs, useWorkflowStore } from "@/features/workflows/store";

export interface BackgroundTasksPillProps {
  onClick: () => void;
  active?: boolean;
  className?: string;
  toolEntry?: string;
}

export function BackgroundTasksPill({ onClick, active = false, className, toolEntry }: BackgroundTasksPillProps) {
  const { t } = useI18n();
  const backgroundJobs = useWorkflowStore((s) => s.backgroundJobs);
  const refreshBackgroundJobs = useWorkflowStore((s) => s.refreshBackgroundJobs);
  const subscribeBackgroundJobs = useWorkflowStore((s) => s.subscribeBackgroundJobs);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void refreshBackgroundJobs();
    void subscribeBackgroundJobs().then((fn) => {
      if (disposed) fn();
      else unlisten = fn;
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [refreshBackgroundJobs, subscribeBackgroundJobs]);

  const count = partitionBackgroundJobs(backgroundJobs).active.length;

  return (
    <Tooltip label={count > 0 ? t("bg.pillTooltip") : t("nav.tasksTooltip")} side="bottom" align="end">
      <button
        type="button"
        data-testid="background-tasks-pill"
        data-tool-entry={toolEntry}
        aria-label={t("nav.toggleTasksAria")}
        aria-pressed={active}
        onClick={onClick}
        className={cn(
          "inline-flex items-center justify-center gap-1 rounded-[6px] whitespace-nowrap shrink-0 transition-[transform,opacity,color,background-color] duration-fast ease-spring active:scale-[0.97]",
          count > 0
            ? "h-7 px-2 border border-accent-cool/40 bg-[var(--accent-cool-soft)] text-accent-cool hover:border-accent-cool/70 text-[11px] font-medium"
            : cn("h-7 w-7 text-ink-secondary hover:bg-subtle hover:text-ink-primary", active && "text-ink-primary bg-subtle"),
          className,
        )}
      >
        {count > 0 ? (
          <>
            <Loader2 className="h-3.5 w-3.5 animate-spin shrink-0" />
            <span className="font-mono tabular-nums shrink-0">{count}</span>
            <span aria-hidden="true" className="h-1.5 w-1.5 rounded-full bg-accent-cool animate-pulse shrink-0" />
          </>
        ) : (
          <ListTodo className="h-4 w-4 text-accent-emerald shrink-0" />
        )}
      </button>
    </Tooltip>
  );
}

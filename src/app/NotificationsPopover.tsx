/**
 * 职责：汇总等待答复的请求、定时任务结果与当前对话的网关实报用量。
 * 边界与依赖：请求复用现有审批 store，用量由事件流注入，任务记录走共享命令。
 * 核心不变量：缺失指标显示未报告，读取失败保留错误；通知只导航到现有审批/任务入口。
 */
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { Bell, RefreshCw } from "lucide-react";
import type { RunUsagePayload, ScheduleRunRecord } from "@/core/bindings";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { useLayoutStore } from "@/core/layoutStore";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";
import { usePendingAsks } from "@/features/ask/store";
import { Button, Tooltip, useDismissPopover } from "@/ui/primitives";

export function NotificationsPopover({
  usage,
  onShowAsk,
}: {
  usage: RunUsagePayload | null;
  onShowAsk?: (conversationId: string) => void;
}) {
  const { t, locale } = useI18n();
  const id = useId();
  const asks = usePendingAsks((state) => state.asks);
  const askError = usePendingAsks((state) => state.loadError);
  const [open, setOpen] = useState(false);
  const [runs, setRuns] = useState<ScheduleRunRecord[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const wrap = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const request = useRef(0);
  const close = () => {
    setOpen(false);
    trigger.current?.focus({ preventScroll: true });
  };
  useDismissPopover(open, close, wrap);
  const load = useCallback(() => {
    const sequence = ++request.current;
    setLoading(true);
    setError(null);
    ipc.listScheduleRuns({ limit: 20 }).then(
      (value) => {
        if (request.current === sequence) {
          setRuns(value);
          setLoading(false);
        }
      },
      (err: unknown) => {
        if (request.current !== sequence) return;
        logWarn("notifications", "schedule_runs_failed", err);
        setError(err);
        setLoading(false);
      },
    );
  }, []);
  useEffect(() => {
    if (!open) return;
    load();
    const timer = window.setInterval(load, 15_000);
    return () => {
      window.clearInterval(timer);
      request.current += 1;
    };
  }, [open, load]);
  const metric = (value: number | null | undefined) =>
    value == null ? t("nav.metricsUnavailable") : value.toLocaleString(locale);
  const status = (value: string) =>
    value === "completed"
      ? t("phase.completed")
      : value === "failed"
        ? t("phase.failed")
        : value === "cancelled"
          ? t("bg.status.cancelled")
          : value === "timed_out"
            ? t("nav.scheduleTimedOut")
            : value;
  return (
    <div ref={wrap} className="relative">
      <Tooltip label={t("nav.notifications")} align="end">
        <Button
          ref={trigger}
          variant="ghost"
          size="icon"
          data-testid="notifications-trigger"
          aria-label={t("nav.notifications")}
          aria-expanded={open}
          aria-controls={open ? id : undefined}
          onClick={() => setOpen((value) => !value)}
          className="relative"
        >
          <Bell className="h-4 w-4" strokeWidth={1.6} />
          {asks.length > 0 && (
            <span className="absolute right-0 top-0 min-w-3 rounded-full bg-accent-rose px-0.5 text-[9px] text-white">
              {asks.length}
            </span>
          )}
        </Button>
      </Tooltip>
      {open && (
        <section
          id={id}
          role="dialog"
          aria-label={t("nav.notifications")}
          data-testid="notifications-popover"
          className="absolute right-0 top-full z-50 mt-2 max-h-[75vh] w-[min(360px,calc(100vw-24px))] overflow-y-auto rounded-xl border border-strong bg-surface p-4 shadow-popover space-y-4"
        >
          <header className="flex items-center justify-between">
            <h2 className="text-sm font-semibold">{t("nav.notifications")}</h2>
            <Button
              size="icon"
              variant="ghost"
              disabled={loading}
              onClick={load}
              aria-label={t("common.refresh")}
            >
              <RefreshCw className="h-3.5 w-3.5" />
            </Button>
          </header>
          <div className="space-y-2">
            <h3 className="text-xs font-medium text-ink-muted">{t("nav.pendingAsks")}</h3>
            {askError != null && (
              <p role="alert" className="text-xs text-accent-rose">
                {describeErrorSummary(askError, t)}{" "}
                <button type="button" onClick={() => void usePendingAsks.getState().load()}>
                  {t("common.retry")}
                </button>
              </p>
            )}
            {asks.length === 0 && askError == null && (
              <p className="text-xs text-ink-secondary">{t("nav.noPendingAsks")}</p>
            )}
            {asks.map((ask) => (
              <button
                key={ask.requestId}
                data-notification-ask={ask.requestId}
                type="button"
                className="block w-full rounded-lg border border-hairline p-2 text-left text-xs hover:bg-subtle"
                onClick={() => {
                  close();
                  onShowAsk?.(ask.conversationId);
                }}
              >
                {ask.summary}
              </button>
            ))}
          </div>
          <div className="space-y-2">
            <h3 className="text-xs font-medium text-ink-muted">{t("nav.scheduleOutcomes")}</h3>
            {loading && runs.length === 0 && (
              <p role="status" className="text-xs">
                {t("common.loading")}
              </p>
            )}
            {error != null && (
              <p role="alert" className="text-xs text-accent-rose">
                {t("nav.notificationLoadError")}: {describeErrorSummary(error, t)}
              </p>
            )}
            {!loading && error == null && runs.length === 0 && (
              <p className="text-xs text-ink-secondary">{t("nav.noScheduleRuns")}</p>
            )}
            {runs.map((run) => (
              <button
                key={run.id}
                type="button"
                data-schedule-run={run.id}
                className="block w-full rounded-lg border border-hairline p-2 text-left text-xs hover:bg-subtle"
                onClick={() => {
                  close();
                  useLayoutStore.getState().openTasksTab("schedules");
                }}
              >
                <span className="font-medium">{status(run.status)}</span>
                <span className="ml-2 text-ink-muted">{new Date(run.startedAt).toLocaleString(locale)}</span>
                <p className="mt-1 break-words text-ink-secondary">{run.summary}</p>
              </button>
            ))}
          </div>
          <div className="space-y-2 border-t border-hairline pt-3">
            <h3 className="text-xs font-medium text-ink-muted">{t("nav.modelMetrics")}</h3>
            <dl className="grid grid-cols-2 gap-2 text-xs">
              <dt>{t("nav.modelInput")}</dt>
              <dd data-testid="notification-input-tokens" className="text-right font-mono">
                {metric(usage?.conversationInputTokens ?? usage?.inputTokens)}
              </dd>
              <dt>{t("nav.modelOutput")}</dt>
              <dd data-testid="notification-output-tokens" className="text-right font-mono">
                {metric(usage?.conversationOutputTokens ?? usage?.outputTokens)}
              </dd>
            </dl>
          </div>
        </section>
      )}
    </div>
  );
}

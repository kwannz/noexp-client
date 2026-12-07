/**
 * 职责：顶部三段式错误与通知浮层（支持悬停暂停/恢复倒计时、复制诊断信息、跳转设置与上报问题）。
 * 边界与依赖：归属 `src/app/`，依赖 `@/core/errors`、`@/ui/motion` 与 `@/ui/utils`。
 * 核心不变量/约束：悬停期间严格保留剩余展示毫秒数；退场动画期间 `inert` 释放指针点击。
 */
import { useEffect, useRef, useState, type ReactNode } from "react";
import { Activity, AlertCircle, Bug, Check, CheckCircle2, Copy, Send, Settings, X } from "lucide-react";
import type { ThreePartErrorView } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { exitingAttrs, presenceClass, usePresentValue } from "@/ui/motion";
import { cn, copyToClipboard } from "@/ui/utils";

const TOAST_INFO_DURATION_MS = 2200;
export const TOAST_ERROR_DURATION_MS = 6500;
export const TOAST_COPIED_RESET_MS = 1800;

export interface ToastMessage {
  id: number;
  kind: "info" | "error";
  text: string;
  errorView?: ThreePartErrorView;
}

export interface ToastClock {
  now: () => number;
  setTimeout: (fn: () => void, delayMs: number) => number;
  clearTimeout: (id: number) => void;
}

export interface ToastAutoDismissController {
  start: (durationMs: number) => void;
  pause: () => void;
  resume: () => void;
  clear: () => void;
}

const defaultClock = (): ToastClock => ({
  now: () => Date.now(),
  setTimeout: (fn, delayMs) => window.setTimeout(fn, delayMs),
  clearTimeout: (id) => window.clearTimeout(id),
});

export function createToastAutoDismissController(
  onDismiss: () => void,
  clock: ToastClock = defaultClock(),
): ToastAutoDismissController {
  let timerId: number | null = null;
  let active = false;
  let paused = false;
  let remainingMs = 0;
  let startedAtMs = 0;

  const stopTimer = () => {
    if (timerId !== null) {
      clock.clearTimeout(timerId);
      timerId = null;
    }
  };
  const schedule = () => {
    stopTimer();
    if (!active || paused) return;
    if (remainingMs <= 0) {
      active = false;
      onDismiss();
      return;
    }
    startedAtMs = clock.now();
    timerId = clock.setTimeout(() => {
      timerId = null;
      active = false;
      remainingMs = 0;
      onDismiss();
    }, remainingMs);
  };

  return {
    start(durationMs: number) {
      stopTimer();
      active = true;
      remainingMs = Math.max(0, durationMs);
      if (!paused) schedule();
    },
    pause() {
      if (paused) return;
      paused = true;
      if (active && timerId !== null) {
        stopTimer();
        remainingMs = Math.max(0, remainingMs - Math.max(0, clock.now() - startedAtMs));
      }
    },
    resume() {
      if (!paused) return;
      paused = false;
      if (active) schedule();
    },
    clear() {
      stopTimer();
      active = false;
      remainingMs = 0;
    },
  };
}

function ActionChip({ className, onClick, testId, children }: {
  className: string;
  onClick: () => void;
  testId?: string;
  children: ReactNode;
}) {
  return (
    <button type="button" onClick={onClick} data-testid={testId}
      className={cn("inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[11px]", className)}>
      {children}
    </button>
  );
}

export function ErrorToast({
  toast, onDismiss, onInspectRun, onReportIssue, onQuickReport, onOpenSettings,
}: {
  toast: ToastMessage | null;
  onDismiss: () => void;
  onInspectRun: (runId: string) => void;
  onReportIssue?: (view: ThreePartErrorView) => void;
  onQuickReport?: (view: ThreePartErrorView) => void;
  onOpenSettings?: () => void;
}) {
  const { t } = useI18n();
  const [copiedId, setCopiedId] = useState<number | null>(null);
  const { value: renderedToast, exiting } = usePresentValue(toast, "base");

  const onDismissRef = useRef(onDismiss);
  onDismissRef.current = onDismiss;
  const autoDismissRef = useRef<ToastAutoDismissController | null>(null);
  if (autoDismissRef.current === null) {
    autoDismissRef.current = createToastAutoDismissController(() => onDismissRef.current());
  }

  useEffect(() => {
    const controller = autoDismissRef.current;
    if (!controller) return;
    if (toast === null) { controller.clear(); return; }
    controller.start(toast.kind === "error" ? TOAST_ERROR_DURATION_MS : TOAST_INFO_DURATION_MS);
    return () => controller.clear();
  }, [toast?.id, toast?.kind, toast]);

  useEffect(() => {
    if (copiedId === null) return;
    const timer = window.setTimeout(() => setCopiedId(null), TOAST_COPIED_RESET_MS);
    return () => window.clearTimeout(timer);
  }, [copiedId]);

  if (!renderedToast) return null;
  const isCopied = copiedId === renderedToast.id;
  const view = renderedToast.kind === "error" ? renderedToast.errorView : undefined;

  return (
    <div className="pointer-events-none fixed top-[58px] left-1/2 -translate-x-1/2 z-[75] max-w-[calc(100vw-32px)]">
      <div key={renderedToast.id} role={renderedToast.kind === "error" ? "alert" : "status"}
        onPointerEnter={() => autoDismissRef.current?.pause()} onPointerLeave={() => autoDismissRef.current?.resume()}
        {...exitingAttrs(exiting)} className={cn(!exiting && "pointer-events-auto", presenceClass(exiting))}>
        <div className={cn(
          "rounded-xl bg-surface border px-3.5 py-2.5 text-[12.5px] shadow-popover",
          renderedToast.kind === "error" ? "border-accent-rose/40 animate-gentle-shake max-w-[420px]" : "border-hairline flex items-center gap-2",
        )}>
          {view ? (
            <div className="space-y-1.5">
              <div className="flex items-start justify-between gap-2">
                <div className="flex items-start gap-2 min-w-0">
                  <AlertCircle className="h-3.5 w-3.5 text-accent-rose shrink-0 mt-0.5" />
                  <div className="min-w-0">
                    <div className="font-medium text-ink-primary">{view.summary}</div>
                    <div className="text-[11.5px] text-ink-secondary mt-0.5">{view.nextStep}</div>
                  </div>
                </div>
                <button type="button" onClick={onDismiss} className="text-ink-muted hover:text-ink-primary shrink-0" aria-label={t("toast.dismissAria")}>
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
              <div className="flex items-center justify-between gap-2 pt-1 border-t border-hairline flex-wrap">
                <span className="font-mono text-[10.5px] text-ink-muted">{view.code}</span>
                <div className="flex items-center gap-1.5 flex-wrap justify-end">
                  {view.action === "open_settings" && onOpenSettings && (
                    <ActionChip onClick={() => { onDismiss(); onOpenSettings(); }}
                      className="border-accent-warm/45 bg-[var(--accent-warm-soft)] font-medium text-accent-warm hover:opacity-90">
                      <Settings className="h-3 w-3" />{t("toast.openSettings")}
                    </ActionChip>
                  )}
                  <ActionChip onClick={() => void copyToClipboard(view.diagnosticText).then((ok) => { if (ok) setCopiedId(renderedToast.id); })}
                    className="border-hairline bg-elevated text-ink-secondary hover:text-ink-primary">
                    {isCopied ? <Check className="h-3 w-3 text-accent-emerald" /> : <Copy className="h-3 w-3" />}
                    {isCopied ? t("diag.diagnosticsCopied") : t("diag.copyDiagnostics")}
                  </ActionChip>
                  {view.runId && (
                    <ActionChip onClick={() => { const rid = view.runId; onDismiss(); if (rid) onInspectRun(rid); }}
                      className="border-accent-cool/35 bg-[var(--accent-cool-soft)] text-accent-cool hover:opacity-90">
                      <Activity className="h-3 w-3" />{t("diag.whatHappened")}
                    </ActionChip>
                  )}
                  {onQuickReport && (
                    <ActionChip testId="toast-quick-report" onClick={() => { onDismiss(); onQuickReport(view); }}
                      className="border-accent-warm/45 bg-[var(--accent-warm-soft)] text-accent-warm hover:opacity-90">
                      <Send className="h-3 w-3" />{t("toast.quickReport")}
                    </ActionChip>
                  )}
                  {onReportIssue && (
                    <ActionChip onClick={() => { onDismiss(); onReportIssue(view); }}
                      className="border-accent-rose/35 bg-accent-rose/10 text-accent-rose hover:opacity-90">
                      <Bug className="h-3 w-3" />{t("toast.reportIssue")}
                    </ActionChip>
                  )}
                </div>
              </div>
            </div>
          ) : (
            <>
              <CheckCircle2 className="h-3.5 w-3.5 text-accent-emerald shrink-0" />
              <span className="text-ink-primary truncate max-w-[340px]">{renderedToast.text}</span>
              <button type="button" onClick={onDismiss} className="text-ink-muted hover:text-ink-primary ml-1" aria-label={t("toast.dismissAria")}>
                <X className="h-3.5 w-3.5" />
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

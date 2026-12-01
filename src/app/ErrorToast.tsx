import { useEffect, useRef, useState } from "react";
import {
  Activity,
  AlertCircle,
  Bug,
  Check,
  CheckCircle2,
  Copy,
  Settings,
  X,
} from "lucide-react";
import type { ThreePartErrorView } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { cn, copyToClipboard } from "@/ui/utils";

const TOAST_INFO_DURATION_MS = 2200;
export const TOAST_ERROR_DURATION_MS = 6500;
export const TOAST_EXIT_DURATION_MS = 180;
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

function getDefaultToastClock(): ToastClock {
  return {
    now: () => Date.now(),
    setTimeout: (fn, delayMs) => window.setTimeout(fn, delayMs),
    clearTimeout: (id) => window.clearTimeout(id),
  };
}

/**
 * Deterministic auto-dismiss timer supporting pointer hover pause/resume while
 * preserving exact remaining display time across hover cycles.
 */
export function createToastAutoDismissController(
  onDismiss: () => void,
  clock: ToastClock = getDefaultToastClock(),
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
      if (!paused) {
        schedule();
      }
    },
    pause() {
      if (paused) return;
      paused = true;
      if (active && timerId !== null) {
        stopTimer();
        const elapsed = Math.max(0, clock.now() - startedAtMs);
        remainingMs = Math.max(0, remainingMs - elapsed);
      }
    },
    resume() {
      if (!paused) return;
      paused = false;
      if (active) {
        schedule();
      }
    },
    clear() {
      stopTimer();
      active = false;
      remainingMs = 0;
    },
  };
}

export function ErrorToast({
  toast,
  onDismiss,
  onInspectRun,
  onReportIssue,
  onOpenSettings,
}: {
  toast: ToastMessage | null;
  onDismiss: () => void;
  onInspectRun: (runId: string) => void;
  onReportIssue?: (view: ThreePartErrorView) => void;
  onOpenSettings?: () => void;
}) {
  const { t } = useI18n();
  const [copiedId, setCopiedId] = useState<number | null>(null);
  const [renderedToast, setRenderedToast] = useState<ToastMessage | null>(toast);
  const [exiting, setExiting] = useState(false);

  const onDismissRef = useRef(onDismiss);
  onDismissRef.current = onDismiss;
  const autoDismissRef = useRef<ToastAutoDismissController | null>(null);
  if (autoDismissRef.current === null) {
    autoDismissRef.current = createToastAutoDismissController(() => {
      onDismissRef.current();
    });
  }

  // Smooth exit transition without instant unmount flash
  useEffect(() => {
    if (toast !== null) {
      setRenderedToast(toast);
      setExiting(false);
      return;
    }
    if (renderedToast === null) return;
    setExiting(true);
    const exitTimer = window.setTimeout(() => {
      setRenderedToast(null);
      setExiting(false);
    }, TOAST_EXIT_DURATION_MS);
    return () => window.clearTimeout(exitTimer);
  }, [toast, renderedToast]);

  // Auto-dismiss timer with hover pause/resume
  useEffect(() => {
    const controller = autoDismissRef.current;
    if (!controller) return;
    if (toast === null) {
      controller.clear();
      return;
    }
    const duration =
      toast.kind === "error"
        ? TOAST_ERROR_DURATION_MS
        : TOAST_INFO_DURATION_MS;
    controller.start(duration);
    return () => controller.clear();
  }, [toast?.id, toast?.kind, toast]);

  // Auto-reset copied confirmation badge after 1.8s
  useEffect(() => {
    if (copiedId === null) return;
    const timer = window.setTimeout(() => {
      setCopiedId(null);
    }, TOAST_COPIED_RESET_MS);
    return () => window.clearTimeout(timer);
  }, [copiedId]);

  if (!renderedToast) return null;

  const isCopied = copiedId === renderedToast.id;

  return (
    <div className="pointer-events-none fixed top-[58px] left-1/2 -translate-x-1/2 z-[75] max-w-[calc(100vw-32px)]">
      {/* Outer wrapper owns enter/exit transition + hover pause; inner wrapper owns error shake */}
      <div
        key={renderedToast.id}
        role={renderedToast.kind === "error" ? "alert" : "status"}
        onPointerEnter={() => autoDismissRef.current?.pause()}
        onPointerLeave={() => autoDismissRef.current?.resume()}
        className={cn(
          "transition-[transform,opacity] duration-[var(--dur-base)] ease-apple-out",
          exiting
            ? "pointer-events-none opacity-0 -translate-y-1.5 scale-[0.98]"
            : "pointer-events-auto opacity-100 translate-y-0 scale-100 animate-surface-enter",
        )}
      >
        <div
          className={cn(
            "rounded-xl bg-surface border px-3.5 py-2.5 text-[12.5px] shadow-popover",
            renderedToast.kind === "error"
              ? "border-accent-rose/40 animate-gentle-shake max-w-[420px]"
              : "border-hairline flex items-center gap-2",
          )}
        >
          {renderedToast.kind === "error" && renderedToast.errorView ? (
            <div className="space-y-1.5">
              <div className="flex items-start justify-between gap-2">
                <div className="flex items-start gap-2 min-w-0">
                  <AlertCircle className="h-3.5 w-3.5 text-accent-rose shrink-0 mt-0.5" />
                  <div className="min-w-0">
                    <div className="font-medium text-ink-primary">
                      {renderedToast.errorView.summary}
                    </div>
                    <div className="text-[11.5px] text-ink-secondary mt-0.5">
                      {renderedToast.errorView.nextStep}
                    </div>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={onDismiss}
                  className="text-ink-muted hover:text-ink-primary shrink-0"
                  aria-label={t("toast.dismissAria")}
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
              <div className="flex items-center justify-between gap-2 pt-1 border-t border-hairline flex-wrap">
                <span className="font-mono text-[10.5px] text-ink-muted">
                  {renderedToast.errorView.code}
                </span>
                <div className="flex items-center gap-1.5 flex-wrap justify-end">
                  {renderedToast.errorView.action === "open_settings" &&
                    onOpenSettings && (
                      <button
                        type="button"
                        onClick={() => {
                          onDismiss();
                          onOpenSettings();
                        }}
                        className="inline-flex items-center gap-1 rounded-md border border-accent-warm/45 bg-[var(--accent-warm-soft)] px-2 py-0.5 text-[11px] font-medium text-accent-warm hover:opacity-90"
                      >
                        <Settings className="h-3 w-3" />
                        {t("toast.openSettings")}
                      </button>
                    )}
                  <button
                    type="button"
                    onClick={() => {
                      if (renderedToast.errorView) {
                        void copyToClipboard(
                          renderedToast.errorView.diagnosticText,
                        ).then((ok) => {
                          if (ok) {
                            setCopiedId(renderedToast.id);
                          }
                        });
                      }
                    }}
                    className="inline-flex items-center gap-1 rounded-md border border-hairline bg-elevated px-2 py-0.5 text-[11px] text-ink-secondary hover:text-ink-primary"
                  >
                    {isCopied ? (
                      <Check className="h-3 w-3 text-accent-emerald" />
                    ) : (
                      <Copy className="h-3 w-3" />
                    )}
                    {isCopied
                      ? t("diag.diagnosticsCopied")
                      : t("diag.copyDiagnostics")}
                  </button>
                  {renderedToast.errorView.runId && (
                    <button
                      type="button"
                      onClick={() => {
                        const rid = renderedToast.errorView?.runId;
                        onDismiss();
                        if (rid) onInspectRun(rid);
                      }}
                      className="inline-flex items-center gap-1 rounded-md border border-accent-cool/35 bg-[var(--accent-cool-soft)] px-2 py-0.5 text-[11px] text-accent-cool hover:opacity-90"
                    >
                      <Activity className="h-3 w-3" />
                      {t("diag.whatHappened")}
                    </button>
                  )}
                  {onReportIssue && (
                    <button
                      type="button"
                      onClick={() => {
                        const view = renderedToast.errorView;
                        onDismiss();
                        if (view) onReportIssue(view);
                      }}
                      className="inline-flex items-center gap-1 rounded-md border border-accent-rose/35 bg-accent-rose/10 px-2 py-0.5 text-[11px] text-accent-rose hover:opacity-90"
                    >
                      <Bug className="h-3 w-3" />
                      {t("toast.reportIssue")}
                    </button>
                  )}
                </div>
              </div>
            </div>
          ) : (
            <>
              <CheckCircle2 className="h-3.5 w-3.5 text-accent-emerald shrink-0" />
              <span className="text-ink-primary truncate max-w-[340px]">
                {renderedToast.text}
              </span>
              <button
                type="button"
                onClick={onDismiss}
                className="text-ink-muted hover:text-ink-primary ml-1"
                aria-label={t("toast.dismissAria")}
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

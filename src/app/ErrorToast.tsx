import { useState } from "react";
import { Activity, AlertCircle, Bug, Check, CheckCircle2, Copy, X } from "lucide-react";
import type { ThreePartErrorView } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { cn, copyToClipboard } from "@/ui/utils";

export interface ToastMessage {
  id: number;
  kind: "info" | "error";
  text: string;
  errorView?: ThreePartErrorView;
}

export function ErrorToast({
  toast,
  onDismiss,
  onInspectRun,
  onReportIssue,
}: {
  toast: ToastMessage | null;
  onDismiss: () => void;
  onInspectRun: (runId: string) => void;
  onReportIssue?: (view: ThreePartErrorView) => void;
}) {
  const { t } = useI18n();
  const [copiedId, setCopiedId] = useState<number | null>(null);

  if (!toast) return null;

  const isCopied = copiedId === toast.id;

  return (
    <div className="pointer-events-none fixed top-[60px] right-4 z-[75] max-w-[calc(100vw-32px)]">
      <div
        key={toast.id}
        role={toast.kind === "error" ? "alert" : "status"}
        className={cn(
          "pointer-events-auto rounded-xl bg-surface border px-3.5 py-2.5 text-[12.5px] shadow-popover animate-surface-enter",
          toast.kind === "error"
            ? "border-accent-rose/40 animate-gentle-shake max-w-[400px]"
            : "border-hairline flex items-center gap-2",
        )}
      >
        {toast.kind === "error" && toast.errorView ? (
          <div className="space-y-1.5">
            <div className="flex items-start justify-between gap-2">
              <div className="flex items-start gap-2 min-w-0">
                <AlertCircle className="h-3.5 w-3.5 text-accent-rose shrink-0 mt-0.5" />
                <div className="min-w-0">
                  <div className="font-medium text-ink-primary">
                    {toast.errorView.summary}
                  </div>
                  <div className="text-[11.5px] text-ink-secondary mt-0.5">
                    {toast.errorView.nextStep}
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
            <div className="flex items-center justify-between gap-2 pt-1 border-t border-hairline">
              <span className="font-mono text-[10.5px] text-ink-muted">
                {toast.errorView.code}
              </span>
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => {
                    if (toast.errorView) {
                      void copyToClipboard(toast.errorView.diagnosticText).then(
                        (ok) => {
                          if (ok) {
                            setCopiedId(toast.id);
                          }
                        },
                      );
                    }
                  }}
                  className="inline-flex items-center gap-1 rounded-md border border-hairline bg-elevated px-2 py-0.5 text-[11px] text-ink-secondary hover:text-ink-primary"
                >
                  {isCopied ? (
                    <Check className="h-3 w-3 text-accent-emerald" />
                  ) : (
                    <Copy className="h-3 w-3" />
                  )}
                  {isCopied ? t("diag.diagnosticsCopied") : t("diag.copyDiagnostics")}
                </button>
                {toast.errorView.runId && (
                  <button
                    type="button"
                    onClick={() => {
                      const rid = toast.errorView?.runId;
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
                      const view = toast.errorView;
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
              {toast.text}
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
  );
}

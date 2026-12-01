import {
  CheckCircle2,
  Circle,
  ClipboardCheck,
  Loader2,
  ShieldCheck,
  Terminal,
  XCircle,
} from "lucide-react";
import type { WorkflowState } from "@/core/bindings";
import { useRound3P2I18n } from "@/core/i18n/locales/round3P2Keys";
import { Badge, Button } from "@/ui/primitives";
import { cn } from "@/ui/utils";

export interface PlanApprovalCardProps {
  workflow: WorkflowState;
  busy?: boolean;
  onApprove: () => void | Promise<void>;
  onCancel?: () => void | Promise<void>;
  className?: string;
}

export function PlanApprovalCard({
  workflow,
  busy = false,
  onApprove,
  onCancel,
  className,
}: PlanApprovalCardProps) {
  const { tr } = useRound3P2I18n();
  const stageLabel = tr(`wf.stage.${workflow.stage}`);

  return (
    <div
      data-testid="plan-approval-card"
      className={cn(
        "rounded-xl border border-accent-warm/45 bg-[var(--accent-warm-soft)]/50 p-3.5 space-y-3",
        className,
      )}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <ClipboardCheck className="h-4 w-4 text-accent-warm shrink-0" />
          <span className="text-[13px] font-semibold text-ink-primary truncate">
            {tr("wf.cardTitle")}
          </span>
        </div>
        <Badge variant="warm" className="shrink-0">
          {tr("wf.cardStageBadge", { stage: stageLabel })}
        </Badge>
      </div>

      {workflow.summary.trim() && (
        <p className="text-[12px] leading-relaxed text-ink-secondary">
          {workflow.summary}
        </p>
      )}

      {workflow.steps.length > 0 && (
        <ol className="space-y-1.5">
          {workflow.steps.map((step, index) => (
            <li
              key={step.id}
              className="flex items-start gap-2 rounded-lg border border-hairline/70 bg-surface/85 px-2.5 py-1.5 text-[12px]"
            >
              {step.done ? (
                <CheckCircle2 className="h-3.5 w-3.5 text-accent-emerald mt-0.5 shrink-0" />
              ) : (
                <Circle className="h-3.5 w-3.5 text-ink-muted mt-0.5 shrink-0" />
              )}
              <div className="min-w-0 flex-1 space-y-1">
                <div className="text-ink-primary">
                  <span className="font-mono text-[11px] text-ink-muted mr-1.5">
                    {index + 1}.
                  </span>
                  <span>{step.title}</span>
                </div>
                {step.verifyCmd && (
                  <div className="inline-flex items-center gap-1 rounded bg-elevated px-1.5 py-0.5 font-mono text-[10.5px] text-ink-secondary">
                    <Terminal className="h-2.5 w-2.5 text-accent-cool shrink-0" />
                    <span className="truncate">
                      {tr("wf.verifyCmdBadge", { cmd: step.verifyCmd })}
                    </span>
                  </div>
                )}
              </div>
            </li>
          ))}
        </ol>
      )}

      <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
        <span className="inline-flex items-center gap-1 text-[11px] text-ink-muted">
          <ShieldCheck className="h-3.5 w-3.5 text-accent-emerald shrink-0" />
          <span>{tr("wf.approveHint")}</span>
        </span>

        <div className="flex items-center gap-1.5 shrink-0">
          {onCancel && (
            <Button
              type="button"
              variant="ghost"
              size="sm"
              data-testid="workflow-cancel-button"
              disabled={busy}
              onClick={() => {
                void onCancel();
              }}
            >
              <XCircle className="h-3.5 w-3.5" />
              <span>{tr("wf.cancelWorkflow")}</span>
            </Button>
          )}
          <Button
            type="button"
            variant="accent"
            size="sm"
            data-testid="workflow-approve-button"
            disabled={busy}
            onClick={() => {
              void onApprove();
            }}
          >
            {busy ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <ClipboardCheck className="h-3.5 w-3.5" />
            )}
            <span>{tr("wf.approveButton")}</span>
          </Button>
        </div>
      </div>
    </div>
  );
}

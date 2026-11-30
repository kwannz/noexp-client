import { CheckCircle2, ShieldAlert, Terminal, XCircle } from "lucide-react";
import type { ApprovalRequest, RiskCategory } from "@/core/bindings";
import { cn } from "@/lib/utils";
import { Badge, Button } from "@/components/ui/primitives";

const RISK_META: Record<
  RiskCategory,
  { label: string; tone: "danger" | "warm"; isSsh?: boolean }
> = {
  payment: { label: "PAYMENT / CHECKOUT", tone: "danger" },
  send_communication: { label: "OUTBOUND SEND", tone: "warm" },
  delete_data: { label: "DESTRUCTIVE DELETE", tone: "danger" },
  captcha_or_2fa: { label: "CAPTCHA / 2FA", tone: "warm" },
  external_submit: { label: "EXTERNAL SUBMIT", tone: "warm" },
  high_risk_ssh: { label: "HIGH-RISK SSH", tone: "danger", isSsh: true },
};

// Reusable Approval Banner (rendered inside SplitWorkspace OR floating z-[70] above drawers)
export function HitlApprovalBanner({
  approvals,
  onResolve,
  floating = false,
}: {
  approvals: ApprovalRequest[];
  onResolve: (requestId: string, approved: boolean) => void;
  floating?: boolean;
}) {
  if (approvals.length === 0) return null;
  const active = approvals[0];
  const meta = RISK_META[active.category] ?? {
    label: active.category.toUpperCase(),
    tone: "danger" as const,
  };

  return (
    <div
      className={cn(
        "border-t border-accent-rose/35 bg-danger-surface p-3.5 space-y-2.5 animate-surface-enter",
        floating &&
          "fixed bottom-5 right-5 z-[70] w-[410px] max-w-[calc(100vw-24px)] rounded-xl border border-accent-rose/45 shadow-popover",
      )}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-center gap-2">
          {meta.isSsh ? (
            <Terminal className="h-4 w-4 text-accent-rose shrink-0" />
          ) : (
            <ShieldAlert className="h-4 w-4 text-accent-rose shrink-0" />
          )}
          <span className="text-[12.5px] font-semibold text-ink-primary">
            {meta.isSsh
              ? "Remote command approval"
              : "Action approval required"}
          </span>
        </div>
        <Badge variant={meta.tone} className="font-mono text-[9.5px] shrink-0">
          {meta.label}
        </Badge>
      </div>

      <p className="text-[12px] leading-relaxed text-ink-secondary">
        {active.summary}
      </p>

      {active.targetUrl && (
        <div className="font-mono text-[11px] text-accent-cool bg-canvas border border-hairline rounded-md px-2.5 py-1 truncate">
          {active.targetUrl}
        </div>
      )}

      {active.actionsPreview.length > 0 && (
        <div className="rounded-md bg-canvas border border-hairline p-2 max-h-[88px] overflow-y-auto font-mono text-[11px] text-ink-secondary space-y-0.5">
          {active.actionsPreview.map((line, idx) => (
            <div key={idx} className="truncate">
              {idx + 1}. {line}
            </div>
          ))}
        </div>
      )}

      <div className="flex items-center justify-between pt-1 gap-2">
        {approvals.length > 1 ? (
          <span className="font-mono text-[10.5px] tabular-nums text-ink-muted">
            +{approvals.length - 1} more pending
          </span>
        ) : (
          <span className="text-[10.5px] text-ink-muted">
            Explicit confirmation required
          </span>
        )}
        <div className="flex items-center gap-2">
          <Button
            variant="danger"
            size="sm"
            onClick={() => onResolve(active.requestId, false)}
          >
            <XCircle className="h-3.5 w-3.5" />
            Reject &amp; Halt
          </Button>
          <Button
            variant="accent"
            size="sm"
            onClick={() => onResolve(active.requestId, true)}
          >
            <CheckCircle2 className="h-3.5 w-3.5" />
            {meta.isSsh ? "Approve Command" : "Approve Action"}
          </Button>
        </div>
      </div>
    </div>
  );
}

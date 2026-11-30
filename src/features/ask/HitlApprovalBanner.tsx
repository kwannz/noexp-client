import { CheckCircle2, ShieldAlert, Terminal, XCircle } from "lucide-react";
import type { ApprovalRequest, RiskCategory } from "@/core/bindings";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { cn } from "@/ui/utils";
import { Badge, Button } from "@/ui/primitives";

const RISK_META: Record<
  RiskCategory,
  { key: TranslationKey; tone: "danger" | "warm"; isSsh?: boolean }
> = {
  payment: { key: "hitl.risk.payment", tone: "danger" },
  send_communication: { key: "hitl.risk.send_communication", tone: "warm" },
  delete_data: { key: "hitl.risk.delete_data", tone: "danger" },
  captcha_or_2fa: { key: "hitl.risk.captcha_or_2fa", tone: "warm" },
  external_submit: { key: "hitl.risk.external_submit", tone: "warm" },
  high_risk_ssh: {
    key: "hitl.risk.high_risk_ssh",
    tone: "danger",
    isSsh: true,
  },
};

// Reusable Confirmation Banner (rendered inside SplitWorkspace OR floating z-[70] above drawers)
export function HitlApprovalBanner({
  approvals,
  onResolve,
  floating = false,
}: {
  approvals: ApprovalRequest[];
  onResolve: (requestId: string, approved: boolean) => void;
  floating?: boolean;
}) {
  const { t } = useI18n();
  if (approvals.length === 0) return null;
  const active = approvals[0];
  const meta = RISK_META[active.category];
  const badgeLabel = meta ? t(meta.key) : active.category.toUpperCase();
  const badgeTone = meta?.tone ?? "danger";
  const isSsh = Boolean(meta?.isSsh);

  return (
    <div
      role="alertdialog"
      aria-label={
        isSsh ? t("hitl.remoteApprovalTitle") : t("hitl.actionApprovalTitle")
      }
      className={cn(
        "border-t border-accent-rose/35 bg-danger-surface p-3.5 space-y-2.5 animate-surface-enter",
        floating &&
          "fixed bottom-5 right-5 z-[70] w-[410px] max-w-[calc(100vw-24px)] rounded-xl border border-accent-rose/45 shadow-popover",
      )}
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-center gap-2">
          {isSsh ? (
            <Terminal className="h-4 w-4 text-accent-rose shrink-0" />
          ) : (
            <ShieldAlert className="h-4 w-4 text-accent-rose shrink-0" />
          )}
          <span className="text-[12.5px] font-semibold text-ink-primary">
            {isSsh
              ? t("hitl.remoteApprovalTitle")
              : t("hitl.actionApprovalTitle")}
          </span>
        </div>
        <Badge variant={badgeTone} className="font-mono text-[9.5px] shrink-0">
          {badgeLabel}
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
            {t("hitl.morePending", { count: approvals.length - 1 })}
          </span>
        ) : (
          <span className="text-[10.5px] text-ink-muted">
            {t("hitl.explicitConfirmation")}
          </span>
        )}
        <div className="flex items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            onClick={() => onResolve(active.requestId, false)}
          >
            <XCircle className="h-3.5 w-3.5" />
            {t("hitl.rejectHalt")}
          </Button>
          <Button
            variant="accent"
            size="sm"
            onClick={() => onResolve(active.requestId, true)}
          >
            <CheckCircle2 className="h-3.5 w-3.5" />
            {isSsh ? t("hitl.approveCommand") : t("hitl.approveAction")}
          </Button>
        </div>
      </div>
    </div>
  );
}

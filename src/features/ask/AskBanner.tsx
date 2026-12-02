import { useEffect, useRef, useState } from "react";
import {
  CheckCircle2,
  Fingerprint,
  Globe,
  KeyRound,
  Layers,
  ShieldAlert,
  Terminal,
  XCircle,
} from "lucide-react";
import type {
  AskDecision,
  AskRequest,
  RiskCategory,
} from "@/core/bindings";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { deriveCommandPrefixCandidate } from "@/core/permissionHelpers";
import { cn } from "@/ui/utils";
import { Badge, Button } from "@/ui/primitives";
import { exitingAttrs, presenceClass, usePresentValue } from "@/ui/motion";
import {
  buildAskCardViewModel,
  filterVisibleActionPreviews,
  formatAskWhyAsked,
  isLocalTerminalApproval,
} from "@/features/ask/askModel";

export function deriveSessionCommandPrefix(req: AskRequest): string | null {
  const vm = buildAskCardViewModel(req);
  if (!vm.allowApproveForRun) return null;
  return deriveCommandPrefixCandidate(req);
}

const RISK_META: Record<
  RiskCategory,
  { key: TranslationKey; tone: "danger" | "warm"; isSsh?: boolean }
> = {
  payment: { key: "ask.risk.payment", tone: "danger" },
  send_communication: { key: "ask.risk.send_communication", tone: "warm" },
  delete_data: { key: "ask.risk.delete_data", tone: "danger" },
  captcha_or_2fa: { key: "ask.risk.captcha_or_2fa", tone: "warm" },
  external_submit: { key: "ask.risk.external_submit", tone: "warm" },
  high_risk_ssh: {
    key: "ask.risk.high_risk_ssh",
    tone: "danger",
    isSsh: true,
  },
  computer_control: {
    key: "ask.risk.computer_control",
    tone: "danger",
  },
};

interface AskBannerProps {
  approvals: AskRequest[];
  /** Sends the answer; resolves to false when it did not go through (the caller reports why). */
  onResolve: (
    requestId: string,
    approved: boolean,
    decision?: AskDecision,
  ) => Promise<boolean>;
  floating?: boolean;
  docked?: boolean;
}

// Unified 6.2 Confirmation Card (docked above Composer, inside SplitWorkspace, OR floating z-[70] above drawers).
// The answer goes out on the click and the answered request leaves the card at once: the
// card plays its exit, inert, while the answer is in flight, so it cannot be answered twice.
// A new request arriving first takes its place. If the answer fails, the request comes back.
export function AskBanner(props: AskBannerProps) {
  const { approvals, onResolve } = props;
  const [answered, setAnswered] = useState<ReadonlySet<string>>(() => new Set());
  const answering = useRef(new Set<string>());

  // Forget answers once their request has left the list.
  useEffect(() => {
    const live = new Set(approvals.map((req) => req.requestId));
    for (const id of answering.current) if (!live.has(id)) answering.current.delete(id);
    setAnswered((prev) =>
      [...prev].every((id) => live.has(id))
        ? prev
        : new Set([...prev].filter((id) => live.has(id))),
    );
  }, [approvals]);

  const unanswered = approvals.filter((req) => !answered.has(req.requestId));
  const { value: shown, exiting } = usePresentValue(
    unanswered.length > 0 ? unanswered : null,
    "base",
  );

  const resolve = (requestId: string, approved: boolean, decision?: AskDecision) => {
    if (answering.current.has(requestId)) return;
    answering.current.add(requestId);
    setAnswered((prev) => new Set(prev).add(requestId));
    void onResolve(requestId, approved, decision).then((sent) => {
      if (sent) return;
      answering.current.delete(requestId);
      setAnswered((prev) => {
        const next = new Set(prev);
        next.delete(requestId);
        return next;
      });
    });
  };

  if (!shown) return null;
  return <AskCard {...props} approvals={shown} onResolve={resolve} exiting={exiting} />;
}

function AskCard({
  approvals,
  onResolve,
  floating = false,
  docked = false,
  exiting,
}: Omit<AskBannerProps, "onResolve"> & {
  onResolve: (requestId: string, approved: boolean, decision?: AskDecision) => void;
  exiting: boolean;
}) {
  const { t } = useI18n();
  const tr = t;

  const active = approvals[0];
  const vm = buildAskCardViewModel(active);
  const sessionPrefix = deriveSessionCommandPrefix(active);
  const isLocalTerminal = isLocalTerminalApproval(active);
  const meta = RISK_META[active.category];
  const badgeLabel = isLocalTerminal
    ? t("ask.risk.local_terminal")
    : meta
      ? t(meta.key)
      : active.category.toUpperCase();
  const badgeTone: "danger" | "warm" = isLocalTerminal
    ? active.ruleLayer === "fixed"
      ? "danger"
      : "warm"
    : (meta?.tone ?? "danger");
  const isSsh =
    (!isLocalTerminal && Boolean(meta?.isSsh)) || active.kind === "trust_host";
  const visiblePreviews = filterVisibleActionPreviews(active.actionsPreview);
  const localizedWhyAsked = formatAskWhyAsked(vm.whyAsked, t);

  const renderKindIcon = () => {
    if (active.kind === "trust_host") {
      return <Fingerprint className="h-4 w-4 text-accent-rose shrink-0" />;
    }
    if (active.kind === "site_access") {
      return <Globe className="h-4 w-4 text-accent-warm shrink-0" />;
    }
    if (active.kind === "enable_capability") {
      return <KeyRound className="h-4 w-4 text-accent-warm shrink-0" />;
    }
    if (isLocalTerminal) {
      return (
        <Terminal
          className={cn(
            "h-4 w-4 shrink-0",
            badgeTone === "danger" ? "text-accent-rose" : "text-accent-warm",
          )}
        />
      );
    }
    if (isSsh) {
      return <Terminal className="h-4 w-4 text-accent-rose shrink-0" />;
    }
    return <ShieldAlert className="h-4 w-4 text-accent-rose shrink-0" />;
  };

  const isHighRisk = badgeTone === "danger" || active.ruleLayer === "fixed";

  return (
    <div
      role="alertdialog"
      aria-label={t(vm.kindKey)}
      {...exitingAttrs(exiting)}
      className={cn(
        "p-3.5 space-y-2.5",
        presenceClass(exiting),
        docked
          ? cn(
              "mx-auto w-full max-w-[780px] rounded-[6px] border",
              isHighRisk
                ? "border-accent-rose/45 bg-danger-surface"
                : "border-accent-warm/50 bg-[var(--accent-warm-soft)]/70",
            )
          : "border-t border-accent-rose/35 bg-danger-surface",
        floating &&
          "fixed bottom-5 right-5 z-[70] w-[440px] max-w-[calc(100vw-24px)] rounded-lg border border-accent-rose/45 shadow-popover",
      )}
    >
      {/* Header: Kind + Risk Category */}
      <div className="flex items-start justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          {renderKindIcon()}
          <span className="text-[12.5px] font-semibold text-ink-primary truncate">
            {t(vm.kindKey)}
          </span>
        </div>
        <div className="flex items-center gap-1 shrink-0">
          {vm.layerKey && vm.layerTone && (
            <Badge variant={vm.layerTone} className="text-[9.5px]">
              {t(vm.layerKey)}
            </Badge>
          )}
          <Badge variant={badgeTone} className="font-mono text-[9.5px]">
            {badgeLabel}
          </Badge>
        </div>
      </div>

      {/* What it wants to do */}
      <p className="text-[12px] leading-relaxed text-ink-primary font-medium">
        {active.summary}
      </p>

      {/* Why confirmation is required + Matched Rule ID */}
      {(localizedWhyAsked || vm.ruleId) && (
        <div className="rounded-lg bg-canvas/85 border border-hairline px-2.5 py-2 space-y-1 text-[11.5px]">
          {localizedWhyAsked && (
            <div>
              <span className="text-[10.5px] uppercase tracking-wider text-ink-muted block">
                {t("ask.whyLabel")}
              </span>
              <span className="text-ink-secondary leading-snug">
                {localizedWhyAsked}
              </span>
            </div>
          )}
          {vm.ruleId && (
            <div className="flex items-center gap-1.5 pt-0.5 text-[11px] text-ink-muted">
              <span>{t("ask.ruleLabel")}:</span>
              <code className="font-mono text-ink-primary bg-elevated px-1.5 py-0.5 rounded border border-hairline">
                {vm.ruleId}
              </code>
            </div>
          )}
        </div>
      )}

      {/* Target URL */}
      {active.targetUrl && (
        <div className="font-mono text-[11px] text-accent-cool bg-canvas border border-hairline rounded-md px-2.5 py-1 truncate">
          {active.targetUrl}
        </div>
      )}

      {/* Matched Snippet OR SSH Host Fingerprint */}
      {vm.matchedSnippet && (
        <div className="rounded-md bg-canvas border border-accent-warm/35 p-2 space-y-1">
          <div className="flex items-center gap-1.5 text-[10px] uppercase tracking-wider text-ink-muted">
            {vm.isFingerprint && (
              <Fingerprint className="h-3 w-3 text-accent-warm shrink-0" />
            )}
            <span>
              {vm.isFingerprint
                ? t("ask.fingerprintLabel")
                : t("ask.matchedContentLabel")}
            </span>
          </div>
          <pre className="font-mono text-[11px] text-ink-primary whitespace-pre-wrap break-all max-h-[84px] overflow-y-auto">
            {vm.matchedSnippet}
          </pre>
        </div>
      )}

      {/* Actions Preview */}
      {visiblePreviews.length > 0 && (
        <div className="rounded-md bg-canvas border border-hairline p-2 max-h-[88px] overflow-y-auto font-mono text-[11px] text-ink-secondary space-y-0.5">
          {visiblePreviews.map((line, idx) => (
            <div key={idx} className="truncate">
              {idx + 1}. {line}
            </div>
          ))}
        </div>
      )}

      {/* Merged Items from Same Run */}
      {vm.mergedItems.length > 0 && (
        <div className="rounded-md bg-canvas/85 border border-hairline p-2 space-y-1">
          <div className="flex items-center gap-1.5 text-[10.5px] font-medium text-ink-secondary">
            <Layers className="h-3 w-3 text-accent-warm shrink-0" />
            <span>
              {t("ask.mergedItemsTitle", { count: vm.mergedItems.length })}
            </span>
          </div>
          <ul className="space-y-0.5 max-h-[80px] overflow-y-auto font-mono text-[10.5px] text-ink-secondary">
            {vm.mergedItems.map((item, idx) => (
              <li key={idx} className="truncate">
                · {item}
              </li>
            ))}
          </ul>
        </div>
      )}

      {/* Footer Actions */}
      <div className="flex flex-wrap items-center justify-between pt-1 gap-2">
        {approvals.length > 1 ? (
          <span className="font-mono text-[10.5px] tabular-nums text-ink-muted">
            {t("ask.morePending", { count: approvals.length - 1 })}
          </span>
        ) : (
          <span className="text-[10.5px] text-ink-muted">
            {t("ask.explicitConfirmation")}
          </span>
        )}
        <div className="flex flex-wrap items-center gap-1.5">
          <Button
            variant="outline"
            size="sm"
            onClick={() =>
              onResolve(active.requestId, false, { decision: "deny" })
            }
          >
            <XCircle className="h-3.5 w-3.5" />
            {t("ask.rejectHalt")}
          </Button>
          {sessionPrefix && (
            <Button
              variant="outline"
              size="sm"
              data-testid="ask-allow-session-prefix"
              onClick={() =>
                onResolve(active.requestId, true, {
                  decision: "allow_session_prefix",
                  prefix: sessionPrefix,
                })
              }
            >
              {tr("ask.allowSessionPrefix", { prefix: sessionPrefix })}
            </Button>
          )}
          {vm.allowConversationFileEdits && (
            <Button
              variant="outline"
              size="sm"
              data-testid="ask-allow-conversation-file-edits"
              onClick={() =>
                onResolve(active.requestId, true, {
                  decision: "approve_for_conversation",
                })
              }
            >
              {tr("ask.allowConversationFileEdits")}
            </Button>
          )}
          {vm.allowApproveForRun && (
            <Button
              variant="outline"
              size="sm"
              onClick={() =>
                onResolve(active.requestId, true, {
                  decision: "approve_for_run",
                })
              }
            >
              {t("ask.approveForRun")}
            </Button>
          )}
          <Button
            variant="accent"
            size="sm"
            onClick={() =>
              onResolve(active.requestId, true, { decision: "approve_once" })
            }
          >
            <CheckCircle2 className="h-3.5 w-3.5" />
            {vm.isFingerprint
              ? t("ask.trustHostApprove")
              : t("ask.approveOnce")}
          </Button>
        </div>
      </div>
    </div>
  );
}

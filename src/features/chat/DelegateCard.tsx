import { useCallback, useState } from "react";
import {
  AlertTriangle,
  Bot,
  Check,
  CheckCircle2,
  Copy,
  Eye,
  FileText,
  Hammer,
  Loader2,
  MapPin,
  Play,
  RotateCcw,
  Search,
  ShieldCheck,
  Terminal,
  Wrench,
  XCircle,
} from "lucide-react";
import type { StoredOutput } from "@/core/bindings";
import type { ArtifactPreview } from "@/core/artifacts";
import { extractPreviewableArtifacts } from "@/core/markdown";
import { ipc } from "@/core/transport";
import { useI18n } from "@/core/i18n";
import {
  formatDelegateRoleLabel,
  getDelegateRoleBadgeVariant,
} from "@/core/delegateRoles";
import { copyToClipboard } from "@/ui/utils";
import { Badge, Button } from "@/ui/primitives";
import type {
  DelegateEvidenceItem,
  DelegateStatusKind,
  ParsedDelegateResult,
  VerificationStatusKind,
} from "@/features/chat/delegateEvidence";

interface EvidenceLoadState {
  loading: boolean;
  ref: StoredOutput | null;
  error: string | null;
}

function RoleIcon({ role }: { role: string }) {
  switch (role) {
    case "researcher":
      return <Search className="h-3 w-3" />;
    case "operator":
      return <Terminal className="h-3 w-3" />;
    case "builder":
      return <Hammer className="h-3 w-3" />;
    case "verifier":
      return <ShieldCheck className="h-3 w-3" />;
    case "general":
      return <Wrench className="h-3 w-3" />;
    default:
      return <Bot className="h-3 w-3" />;
  }
}

function statusBadgeProps(
  status: DelegateStatusKind,
  missingEvidenceDowngraded: boolean,
): {
  variant: "emerald" | "warm" | "danger" | "neutral";
  key:
    | "delegate.status.completed"
    | "delegate.status.incomplete"
    | "delegate.status.incompleteNoEvidence"
    | "delegate.status.failed"
    | "delegate.status.cancelled";
} {
  if (status === "completed") {
    return { variant: "emerald", key: "delegate.status.completed" };
  }
  if (status === "incomplete") {
    return {
      variant: "warm",
      key: missingEvidenceDowngraded
        ? "delegate.status.incompleteNoEvidence"
        : "delegate.status.incomplete",
    };
  }
  if (status === "failed") {
    return { variant: "danger", key: "delegate.status.failed" };
  }
  return { variant: "neutral", key: "delegate.status.cancelled" };
}

function verificationBadgeProps(status: VerificationStatusKind): {
  variant: "emerald" | "warm" | "danger" | "cool";
  key:
    | "delegate.verification.passed"
    | "delegate.verification.reworkedPassed"
    | "delegate.verification.failed"
    | "delegate.verification.pending";
} | null {
  switch (status) {
    case "passed":
      return { variant: "emerald", key: "delegate.verification.passed" };
    case "reworked_passed":
      return {
        variant: "emerald",
        key: "delegate.verification.reworkedPassed",
      };
    case "failed":
      return { variant: "danger", key: "delegate.verification.failed" };
    case "pending":
      return { variant: "cool", key: "delegate.verification.pending" };
    default:
      return null;
  }
}

export interface DelegateCardProps {
  result: ParsedDelegateResult;
  conversationId?: string | null;
  messageId?: string;
  locatableMessageIds?: ReadonlySet<string>;
  onPreviewArtifact?: (artifact: ArtifactPreview) => void;
  onLocateMessage?: (messageId: string) => void;
}

export function DelegateCard({
  result,
  conversationId,
  messageId,
  locatableMessageIds,
  onPreviewArtifact,
  onLocateMessage,
}: DelegateCardProps) {
  const { t } = useI18n();
  const [expandedRefId, setExpandedRefId] = useState<string | null>(null);
  const [evidenceStateByRef, setEvidenceStateByRef] = useState<
    Record<string, EvidenceLoadState>
  >({});
  const [copiedRefId, setCopiedRefId] = useState<string | null>(null);

  const statusMeta = statusBadgeProps(
    result.status,
    result.missingEvidenceDowngraded,
  );
  const verifyMeta = verificationBadgeProps(result.verificationStatus);
  const roleVariant = getDelegateRoleBadgeVariant(result.role);

  const handleInspectEvidence = useCallback(
    async (item: DelegateEvidenceItem) => {
      if (expandedRefId === item.refId) {
        setExpandedRefId(null);
        return;
      }
      setExpandedRefId(item.refId);
      const existing = evidenceStateByRef[item.refId];
      if (existing?.ref || existing?.loading) return;

      setEvidenceStateByRef((prev) => ({
        ...prev,
        [item.refId]: { loading: true, ref: null, error: null },
      }));
      try {
        const fetched = await ipc.fetchStoredOutput(item.refId, conversationId);
        setEvidenceStateByRef((prev) => ({
          ...prev,
          [item.refId]: { loading: false, ref: fetched, error: null },
        }));
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err);
        setEvidenceStateByRef((prev) => ({
          ...prev,
          [item.refId]: { loading: false, ref: null, error: message },
        }));
      }
    },
    [conversationId, expandedRefId, evidenceStateByRef],
  );

  const handleCopyRefId = useCallback(async (refId: string) => {
    if (await copyToClipboard(refId)) {
      setCopiedRefId(refId);
      setTimeout(
        () => setCopiedRefId((curr) => (curr === refId ? null : curr)),
        1500,
      );
    }
  }, []);

  const expandedItem = expandedRefId
    ? result.evidence.find((e) => e.refId === expandedRefId) ?? null
    : null;
  const expandedState = expandedRefId
    ? evidenceStateByRef[expandedRefId] ?? null
    : null;
  const evidence = expandedState?.ref;
  const previewableArtifacts = evidence
    ? extractPreviewableArtifacts(evidence.content, evidence.refId)
        .map(item => ({ ...item, messageId, offloadRefId: evidence.refId }))
    : [];

  return (
    <div
      data-testid="delegate-result-card"
      data-delegate-role={result.role}
      data-delegate-status={result.status}
      className="my-2.5 rounded-2xl border border-hairline bg-surface px-3.5 py-3 shadow-sm"
    >
      {/* Card Header: Role, Status, Verification & Rework Badges */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-1.5">
          <Badge variant={roleVariant}>
            <RoleIcon role={result.role} />
            <span>{formatDelegateRoleLabel(t, result.role, false)}</span>
          </Badge>

          <Badge variant={statusMeta.variant}>
            {result.status === "completed" ? (
              <CheckCircle2 className="h-2.5 w-2.5" />
            ) : result.status === "failed" ? (
              <XCircle className="h-2.5 w-2.5" />
            ) : (
              <AlertTriangle className="h-2.5 w-2.5" />
            )}
            <span>{t(statusMeta.key)}</span>
          </Badge>

          {verifyMeta && (
            <Badge variant={verifyMeta.variant}>
              <ShieldCheck className="h-2.5 w-2.5" />
              <span>{t(verifyMeta.key)}</span>
            </Badge>
          )}

          {result.reworkCount > 0 && (
            <Badge variant="warm">
              <RotateCcw className="h-2.5 w-2.5" />
              <span>
                {t("delegate.reworkBadge", { count: result.reworkCount })}
              </span>
            </Badge>
          )}
        </div>

        {result.runId && (
          <span className="font-mono text-[10.5px] text-ink-muted truncate max-w-[180px]">
            {result.runId}
          </span>
        )}
      </div>

      {/* Missing Evidence Hard-Rule Notice */}
      {result.missingEvidenceDowngraded && (
        <div className="mt-2 flex items-start gap-2 rounded-xl border border-accent-warm/35 bg-[var(--accent-warm-soft)] px-2.5 py-1.5 text-[11.5px] text-accent-warm">
          <AlertTriangle className="h-3.5 w-3.5 mt-0.5 shrink-0" />
          <span>{t("delegate.noEvidenceWarning")}</span>
        </div>
      )}

      {/* Conclusion */}
      {result.conclusion && (
        <div className="mt-2 text-[13px] leading-relaxed text-ink-primary whitespace-pre-wrap break-words">
          {result.conclusion}
        </div>
      )}

      {/* Verifier Note */}
      {result.verifierNote && (
        <div className="mt-2 rounded-xl border border-hairline bg-subtle/50 px-2.5 py-1.5 text-[11.5px] text-ink-secondary">
          <span className="font-medium text-ink-primary">
            {t("delegate.verifierFeedbackLabel")}:{" "}
          </span>
          <span>{result.verifierNote}</span>
        </div>
      )}

      {/* Evidence Pills */}
      {result.evidence.length > 0 && (
        <div className="mt-2.5 border-t border-hairline pt-2">
          <div className="mb-1.5 text-[11px] font-medium text-ink-muted">
            {t("delegate.evidenceLabel", { count: result.evidence.length })}
          </div>
          <div className="flex flex-wrap gap-1.5">
            {result.evidence.map((item) => {
              const isExpanded = expandedRefId === item.refId;
              const isLocatable = Boolean(
                onLocateMessage && locatableMessageIds?.has(item.refId),
              );
              return (
                <div
                  key={item.refId}
                  className="inline-flex items-center gap-1 rounded-lg border border-hairline bg-elevated/70 px-2 py-1 text-[11px]"
                >
                  <FileText className="h-3 w-3 text-accent-cool shrink-0" />
                  <span className="font-mono text-ink-primary max-w-[180px] truncate">
                    {item.label ?? item.refId}
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleInspectEvidence(item)}
                    className="inline-flex items-center gap-0.5 rounded px-1.5 py-0.5 text-[10.5px] font-medium text-accent-cool hover:bg-subtle transition-colors"
                  >
                    <Eye className="h-2.5 w-2.5" />
                    <span>
                      {isExpanded
                        ? t("delegate.hideEvidence")
                        : t("delegate.viewEvidence")}
                    </span>
                  </button>
                  {isLocatable && onLocateMessage && (
                    <button
                      type="button"
                      onClick={() => onLocateMessage(item.refId)}
                      className="inline-flex items-center gap-0.5 rounded px-1.5 py-0.5 text-[10.5px] font-medium text-accent-warm hover:bg-subtle transition-colors"
                    >
                      <MapPin className="h-2.5 w-2.5" />
                      <span>{t("delegate.locateMessage")}</span>
                    </button>
                  )}
                </div>
              );
            })}
          </div>

          {/* Inline Stored-Output Evidence Inspector */}
          {expandedItem && expandedState && (
            <div className="mt-2 rounded-xl border border-hairline bg-elevated/60 p-2.5 text-[11.5px]">
              <div className="flex flex-wrap items-center justify-between gap-2 pb-1.5 border-b border-hairline">
                <div className="flex flex-wrap items-center gap-1.5 font-mono text-[10.5px] text-ink-muted">
                  <span className="text-ink-primary font-medium">
                    {expandedItem.refId}
                  </span>
                  {expandedState.ref?.source && (
                    <span>
                      ·{" "}
                      {t("delegate.evidenceSource", {
                        source: expandedState.ref.source,
                      })}
                    </span>
                  )}
                  {expandedState.ref && (
                    <span>
                      ·{" "}
                      {t("delegate.evidenceChars", {
                        chars: expandedState.ref.totalChars,
                      })}
                    </span>
                  )}
                </div>
                <div className="flex items-center gap-1">
                  {onPreviewArtifact && previewableArtifacts.length > 0 && (
                    <Button
                      size="xs"
                      variant="accent"
                      onClick={() => onPreviewArtifact(previewableArtifacts[0])}
                    >
                      <Play className="h-2.5 w-2.5" />
                      {t("delegate.openPreview")}
                    </Button>
                  )}
                  <Button
                    size="xs"
                    variant="ghost"
                    onClick={() => void handleCopyRefId(expandedItem.refId)}
                  >
                    {copiedRefId === expandedItem.refId ? (
                      <Check className="h-2.5 w-2.5 text-accent-emerald" />
                    ) : (
                      <Copy className="h-2.5 w-2.5" />
                    )}
                    {t("delegate.copyRefId")}
                  </Button>
                </div>
              </div>

              {expandedState.loading ? (
                <div className="flex items-center gap-2 py-3 text-ink-muted">
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  <span>{t("delegate.loadingEvidence")}</span>
                </div>
              ) : expandedState.error ? (
                <div
                  role="alert"
                  className="mt-2 rounded-lg border border-accent-rose/30 bg-[var(--accent-rose-soft)] px-2.5 py-1.5 text-accent-rose"
                >
                  {t("delegate.evidenceError", { error: expandedState.error })}
                </div>
              ) : expandedState.ref ? (
                <pre className="mt-2 max-h-[220px] overflow-auto rounded-lg bg-surface p-2 font-mono text-[11px] leading-relaxed text-ink-secondary whitespace-pre-wrap break-words">
                  {expandedState.ref.content}
                </pre>
              ) : null}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

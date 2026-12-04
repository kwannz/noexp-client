/**
 * 职责：子代理委派结果卡片（角色/状态/验收/返工徽章、缺证据警告、按需拉取存储输出证据及产物预览）。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `@/core/delegateRoles`、`@/core/markdown`、`@/core/transport` 与 `@/ui/primitives`。
 * 核心不变量/约束：证据内容仅在用户展开时按 `refId` 拉取并缓存；失败明示错误摘要。
 */
import { useCallback, useState } from "react";
import {
  AlertTriangle, Bot, Check, CheckCircle2, Copy, Eye, FileText, Hammer,
  Loader2, MapPin, Play, RotateCcw, Search, ShieldCheck, Terminal, Wrench, XCircle,
} from "lucide-react";
import type { ArtifactPreview } from "@/core/artifacts";
import type { StoredOutput } from "@/core/bindings";
import { formatDelegateRoleLabel, getDelegateRoleBadgeVariant } from "@/core/delegateRoles";
import { describeAppError } from "@/core/errors";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { extractPreviewableArtifacts } from "@/core/markdown";
import { ipc } from "@/core/transport";
import { Badge, Button } from "@/ui/primitives";
import { statusTone } from "@/ui/status";
import { copyToClipboard } from "@/ui/utils";
import type {
  DelegateEvidenceItem, DelegateStatusKind, ParsedDelegateResult, VerificationStatusKind,
} from "@/features/chat/delegateEvidence";

interface EvidenceLoadState {
  loading: boolean;
  ref: StoredOutput | null;
  error: string | null;
}

const ROLE_ICONS: Record<string, typeof Bot> = {
  researcher: Search,
  operator: Terminal,
  builder: Hammer,
  verifier: ShieldCheck,
  general: Wrench,
};

const DELEGATE_TONES = { incomplete: "warm", reworked_passed: "emerald" } as const;

function statusKey(status: DelegateStatusKind, downgraded: boolean): TranslationKey {
  if (status === "incomplete") return downgraded ? "delegate.status.incompleteNoEvidence" : "delegate.status.incomplete";
  return `delegate.status.${status}`;
}

const VERIFY_KEYS: Record<Exclude<VerificationStatusKind, null>, TranslationKey> = {
  passed: "delegate.verification.passed",
  reworked_passed: "delegate.verification.reworkedPassed",
  failed: "delegate.verification.failed",
  pending: "delegate.verification.pending",
};

export interface DelegateCardProps {
  result: ParsedDelegateResult;
  conversationId?: string | null;
  messageId?: string;
  locatableMessageIds?: ReadonlySet<string>;
  onPreviewArtifact?: (artifact: ArtifactPreview) => void;
  onLocateMessage?: (messageId: string) => void;
}

export function DelegateCard({
  result, conversationId, messageId, locatableMessageIds, onPreviewArtifact, onLocateMessage,
}: DelegateCardProps) {
  const { t } = useI18n();
  const [expandedRefId, setExpandedRefId] = useState<string | null>(null);
  const [evidenceStateByRef, setEvidenceStateByRef] = useState<Record<string, EvidenceLoadState>>({});
  const [copiedRefId, setCopiedRefId] = useState<string | null>(null);

  const RoleIcon = ROLE_ICONS[result.role] ?? Bot;
  const verifyLabelKey = result.verificationStatus ? VERIFY_KEYS[result.verificationStatus] : null;
  const StatusIcon = result.status === "completed" ? CheckCircle2 : result.status === "failed" ? XCircle : AlertTriangle;

  const handleInspectEvidence = useCallback(async (item: DelegateEvidenceItem) => {
    if (expandedRefId === item.refId) { setExpandedRefId(null); return; }
    setExpandedRefId(item.refId);
    const existing = evidenceStateByRef[item.refId];
    if (existing?.ref || existing?.loading) return;
    setEvidenceStateByRef((prev) => ({ ...prev, [item.refId]: { loading: true, ref: null, error: null } }));
    try {
      const fetched = await ipc.fetchStoredOutput(item.refId, conversationId);
      setEvidenceStateByRef((prev) => ({ ...prev, [item.refId]: { loading: false, ref: fetched, error: null } }));
    } catch (err) {
      setEvidenceStateByRef((prev) => ({ ...prev, [item.refId]: { loading: false, ref: null, error: describeAppError(err, t).summary } }));
    }
  }, [conversationId, expandedRefId, evidenceStateByRef, t]);

  const handleCopyRefId = useCallback(async (refId: string) => {
    if (!(await copyToClipboard(refId))) return;
    setCopiedRefId(refId);
    setTimeout(() => setCopiedRefId((curr) => (curr === refId ? null : curr)), 1500);
  }, []);

  const expandedItem = expandedRefId ? result.evidence.find((e) => e.refId === expandedRefId) ?? null : null;
  const expandedState = expandedRefId ? evidenceStateByRef[expandedRefId] ?? null : null;
  const evidence = expandedState?.ref;
  const previewableArtifacts = evidence
    ? extractPreviewableArtifacts(evidence.content, evidence.refId)
        .map((item) => ({ ...item, messageId, conversationId: conversationId ?? undefined, offloadRefId: evidence.refId }))
    : [];

  return (
    <div data-testid="delegate-result-card" data-delegate-role={result.role} data-delegate-status={result.status}
      className="my-2.5 rounded-2xl border border-hairline bg-surface px-3.5 py-3 shadow-sm">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-1.5">
          <Badge variant={getDelegateRoleBadgeVariant(result.role)}>
            <RoleIcon className="h-3 w-3" /><span>{formatDelegateRoleLabel(t, result.role, false)}</span>
          </Badge>
          <Badge variant={statusTone(result.status, DELEGATE_TONES)}>
            <StatusIcon className="h-2.5 w-2.5" /><span>{t(statusKey(result.status, result.missingEvidenceDowngraded))}</span>
          </Badge>
          {verifyLabelKey && result.verificationStatus && (
            <Badge variant={statusTone(result.verificationStatus, DELEGATE_TONES)}>
              <ShieldCheck className="h-2.5 w-2.5" /><span>{t(verifyLabelKey)}</span>
            </Badge>
          )}
          {result.reworkCount > 0 && (
            <Badge variant="warm">
              <RotateCcw className="h-2.5 w-2.5" /><span>{t("delegate.reworkBadge", { count: result.reworkCount })}</span>
            </Badge>
          )}
        </div>
        {result.runId && <span className="font-mono text-[10.5px] text-ink-muted truncate max-w-[180px]">{result.runId}</span>}
      </div>

      {result.missingEvidenceDowngraded && (
        <div className="mt-2 flex items-start gap-2 rounded-xl border border-accent-warm/35 bg-[var(--accent-warm-soft)] px-2.5 py-1.5 text-[11.5px] text-accent-warm">
          <AlertTriangle className="h-3.5 w-3.5 mt-0.5 shrink-0" /><span>{t("delegate.noEvidenceWarning")}</span>
        </div>
      )}

      {result.conclusion && (
        <div className="mt-2 text-[13px] leading-relaxed text-ink-primary whitespace-pre-wrap break-words">{result.conclusion}</div>
      )}

      {result.verifierNote && (
        <div className="mt-2 rounded-xl border border-hairline bg-subtle/50 px-2.5 py-1.5 text-[11.5px] text-ink-secondary">
          <span className="font-medium text-ink-primary">{t("delegate.verifierFeedbackLabel")}: </span>
          <span>{result.verifierNote}</span>
        </div>
      )}

      {result.evidence.length > 0 && (
        <div className="mt-2.5 border-t border-hairline pt-2">
          <div className="mb-1.5 text-[11px] font-medium text-ink-muted">
            {t("delegate.evidenceLabel", { count: result.evidence.length })}
          </div>
          <div className="flex flex-wrap gap-1.5">
            {result.evidence.map((item) => {
              const isExpanded = expandedRefId === item.refId;
              const isLocatable = Boolean(onLocateMessage && locatableMessageIds?.has(item.refId));
              return (
                <div key={item.refId} className="inline-flex items-center gap-1 rounded-lg border border-hairline bg-elevated/70 px-2 py-1 text-[11px]">
                  <FileText className="h-3 w-3 text-accent-cool shrink-0" />
                  <span className="font-mono text-ink-primary max-w-[180px] truncate">{item.label ?? item.refId}</span>
                  <button type="button" onClick={() => void handleInspectEvidence(item)}
                    className="inline-flex items-center gap-0.5 rounded px-1.5 py-0.5 text-[10.5px] font-medium text-accent-cool hover:bg-subtle transition-colors">
                    <Eye className="h-2.5 w-2.5" /><span>{t(isExpanded ? "delegate.hideEvidence" : "delegate.viewEvidence")}</span>
                  </button>
                  {isLocatable && onLocateMessage && (
                    <button type="button" onClick={() => onLocateMessage(item.refId)}
                      className="inline-flex items-center gap-0.5 rounded px-1.5 py-0.5 text-[10.5px] font-medium text-accent-warm hover:bg-subtle transition-colors">
                      <MapPin className="h-2.5 w-2.5" /><span>{t("delegate.locateMessage")}</span>
                    </button>
                  )}
                </div>
              );
            })}
          </div>

          {expandedItem && expandedState && (
            <div className="mt-2 rounded-xl border border-hairline bg-elevated/60 p-2.5 text-[11.5px]">
              <div className="flex flex-wrap items-center justify-between gap-2 pb-1.5 border-b border-hairline">
                <div className="flex flex-wrap items-center gap-1.5 font-mono text-[10.5px] text-ink-muted">
                  <span className="text-ink-primary font-medium">{expandedItem.refId}</span>
                  {expandedState.ref?.source && <span>· {t("delegate.evidenceSource", { source: expandedState.ref.source })}</span>}
                  {expandedState.ref && <span>· {t("delegate.evidenceChars", { chars: expandedState.ref.totalChars })}</span>}
                </div>
                <div className="flex items-center gap-1">
                  {onPreviewArtifact && previewableArtifacts.length > 0 && (
                    <Button size="xs" variant="accent" onClick={() => onPreviewArtifact(previewableArtifacts[0])}>
                      <Play className="h-2.5 w-2.5" />{t("delegate.openPreview")}
                    </Button>
                  )}
                  <Button size="xs" variant="ghost" onClick={() => void handleCopyRefId(expandedItem.refId)}>
                    {copiedRefId === expandedItem.refId ? <Check className="h-2.5 w-2.5 text-accent-emerald" /> : <Copy className="h-2.5 w-2.5" />}
                    {t("delegate.copyRefId")}
                  </Button>
                </div>
              </div>

              {expandedState.loading ? (
                <div className="flex items-center gap-2 py-3 text-ink-muted">
                  <Loader2 className="h-3.5 w-3.5 animate-spin" /><span>{t("delegate.loadingEvidence")}</span>
                </div>
              ) : expandedState.error ? (
                <div role="alert" className="mt-2 rounded-lg border border-accent-rose/30 bg-[var(--accent-rose-soft)] px-2.5 py-1.5 text-accent-rose">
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

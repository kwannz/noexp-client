/**
 * 职责：问题反馈提交（含源码定位上下文、脱敏诊断预览与账号邮箱对齐）、一键合并上报与本地反馈收件箱。
 * 边界与依赖：依赖 `@/ui/EntityDrawer`、`@/ui/primitives`、`@/core/errors` 与 `./store`。
 * 核心不变量/约束：所有输入回车均经 `isImeComposing` 保护；账号同步不覆盖用户手填邮箱；一键上报不重置草稿。
 */
import { useEffect, useMemo, useRef, useState } from "react";
import { Bug, Check, ChevronDown, ChevronRight, Copy, FileCode2, Loader2, RefreshCw, Send, ShieldCheck, Trash2 } from "lucide-react";
import type { FeedbackReport, FeedbackStatus } from "@/core/bindings";
import { describeErrorSummary } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { ConfirmDeleteModal, EntityDrawer, FilterSearchBar, TagListInput } from "@/ui/EntityDrawer";
import { Badge, Button, InlineNotice } from "@/ui/primitives";
import { copyToClipboard } from "@/ui/utils";
import { buildRedactedDiagnosticPreview, formatErrorSourceLocation, formatIssueFixBundle, normalizeFeedbackTag, useFeedbackStore } from "@/features/feedback/store";

const FEEDBACK_STATUSES: readonly FeedbackStatus[] = ["open", "triaged", "resolved"];
const STATUS_BADGE: Record<FeedbackStatus, "danger" | "warm" | "emerald"> = {
  open: "danger", triaged: "warm", resolved: "emerald",
};

const CONTACT_EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const FEEDBACK_TABS: readonly ("compose" | "inbox")[] = ["compose", "inbox"];

export function FeedbackDrawer({
  open, onClose, embedded = false, accountSignedIn = false, accountEmail = null,
  activeConversationId = null, onQuickReportDone,
}: {
  open: boolean;
  onClose: () => void;
  embedded?: boolean;
  accountSignedIn?: boolean;
  accountEmail?: string | null;
  activeConversationId?: string | null;
  onQuickReportDone?: (report: FeedbackReport) => void;
}) {
  const { t } = useI18n();
  const {
    activeTab, draft, submitting, submitError, lastSubmittedReport, reports,
    loadingReports, listError, statusFilter, tagFilter, updatingId, retryingId, deletingId,
    contactEmailEditedByUser, setActiveTab, updateDraft, clearErrorContext, setStatusFilter,
    setTagFilter, loadReports, submit, retryUpload, setReportStatus, removeReport,
    syncAccountEmail, quickReportAndUpload,
  } = useFeedbackStore();

  const [validationError, setValidationError] = useState<string | null>(null);
  const [previewExpanded, setPreviewExpanded] = useState(false);
  const [expandedDiagId, setExpandedDiagId] = useState<string | null>(null);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [pendingDeleteReport, setPendingDeleteReport] = useState<FeedbackReport | null>(null);

  const sourceLocation = formatErrorSourceLocation(draft.sourceFile, draft.sourceLine);
  const hasErrorContext = Boolean(draft.errorCode || sourceLocation || draft.modulePath || draft.runId);
  const diagnosticPreview = useMemo(() => buildRedactedDiagnosticPreview(draft), [draft]);
  const syncedEmail = accountEmail?.trim() || null;

  useEffect(() => {
    syncAccountEmail(accountEmail ?? null);
  }, [accountEmail, syncAccountEmail]);

  useEffect(() => {
    if (open) void loadReports();
  }, [open, loadReports]);

  const prevTagFilterRef = useRef(tagFilter);
  useEffect(() => {
    if (prevTagFilterRef.current === tagFilter) return;
    prevTagFilterRef.current = tagFilter;
    if (!open || activeTab !== "inbox") return;
    if (tagFilter === "") {
      void loadReports({ tag: "" });
      return;
    }
    const timer = window.setTimeout(() => {
      void loadReports({ tag: tagFilter });
    }, 150);
    return () => window.clearTimeout(timer);
  }, [open, activeTab, tagFilter, loadReports]);

  const handleSubmit = async () => {
    if (!draft.title.trim()) return setValidationError(t("feedback.validationTitleRequired"));
    if (!draft.description.trim()) return setValidationError(t("feedback.validationDescRequired"));
    const trimmedEmail = draft.contactEmail.trim();
    if (draft.uploadToGateway && trimmedEmail && !CONTACT_EMAIL_RE.test(trimmedEmail)) {
      return setValidationError(t("feedback.validationEmailInvalid"));
    }
    setValidationError(null);
    await submit();
  };

  const handleQuickReport = async () => {
    setValidationError(null);
    const draftEmail = draft.contactEmail.trim();
    const preferredEmail = contactEmailEditedByUser ? (draftEmail || null) : (draftEmail || syncedEmail);
    const report = await quickReportAndUpload({
      title: draft.title.trim() || undefined,
      description: draft.description.trim() || undefined,
      errorCode: draft.errorCode,
      sourceFile: draft.sourceFile,
      sourceLine: draft.sourceLine,
      modulePath: draft.modulePath,
      runId: draft.runId,
      conversationId: draft.conversationId ?? activeConversationId ?? null,
      tags: draft.tags,
      summary: draft.title.trim() || null,
      nextStep: null,
      diagnosticText: null,
      contactEmail: preferredEmail,
      fallbackTitle: draft.title.trim() || undefined,
    });
    if (report) onQuickReportDone?.(report);
  };

  const handleCopyDiag = async (id: string, jsonText: string) => {
    if (await copyToClipboard(jsonText)) {
      setCopiedId(id);
      setTimeout(() => setCopiedId((curr) => (curr === id ? null : curr)), 1500);
    }
  };

  return (
    <EntityDrawer open={open} onClose={onClose} embedded={embedded} title={t("feedback.title")}
      subtitle={t("feedback.subtitle")} loading={loadingReports}>
      <div className="flex items-center justify-between gap-2 border-b border-hairline pb-2.5">
        <div className="flex items-center gap-1.5">
          {FEEDBACK_TABS.map((tab) => (
            <button key={tab} type="button" onClick={() => { setActiveTab(tab); if (tab === "inbox") void loadReports(); }}
              className={`rounded-lg px-3 py-1.5 text-xs font-medium transition-colors ${
                activeTab === tab ? "bg-primary/10 text-ink-primary border border-primary/40"
                  : "text-ink-secondary hover:bg-subtle hover:text-ink-primary border border-transparent"
              }`}>
              {tab === "compose" ? t("feedback.tabCompose") : t("feedback.tabInbox", { count: reports.length })}
            </button>
          ))}
        </div>
        {activeTab === "inbox" && !embedded && (
          <Button size="xs" variant="outline" disabled={loadingReports} onClick={() => void loadReports()}>
            <RefreshCw className={loadingReports ? "h-3 w-3 animate-spin" : "h-3 w-3"} />{t("common.refresh")}
          </Button>
        )}
      </div>

      {activeTab === "compose" ? (
        <div className="space-y-3">
          {lastSubmittedReport && (
            <InlineNotice tone={lastSubmittedReport.remoteStatus === "failed" ? "error" : "success"}
              action={!lastSubmittedReport.remoteTicketId ? (
                <Button data-testid="feedback-banner-retry-btn" size="xs" variant="outline"
                  disabled={retryingId === lastSubmittedReport.id}
                  onClick={() => void retryUpload(lastSubmittedReport.id)}>
                  {retryingId === lastSubmittedReport.id
                    ? <Loader2 className="h-3 w-3 animate-spin" />
                    : <Send className="h-3 w-3" />}
                  {t(retryingId === lastSubmittedReport.id ? "feedback.retryingUpload" : "feedback.retryUpload")}
                </Button>
              ) : undefined}>
              {lastSubmittedReport.remoteTicketId
                ? t("feedback.submittedRemoteBanner", { ticketId: lastSubmittedReport.remoteTicketId, id: lastSubmittedReport.id })
                : lastSubmittedReport.remoteStatus === "failed"
                  ? t("feedback.submittedLocalFallbackBanner", { id: lastSubmittedReport.id })
                  : t("feedback.submittedBanner", { id: lastSubmittedReport.id })}
            </InlineNotice>
          )}
          <div className="rounded-xl border border-accent-warm/35 bg-[var(--accent-warm-soft)]/40 p-3 space-y-2">
            <Button data-testid="feedback-quick-report-btn" variant="accent" size="md"
              className="w-full" disabled={submitting} onClick={() => void handleQuickReport()}>
              {submitting ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Send className="h-3.5 w-3.5" />}
              {t(submitting ? "feedback.quickReportRunning" : "feedback.quickReportButton")}
            </Button>
            <p className="text-[11px] leading-relaxed text-ink-muted">{t("feedback.quickReportDesc")}</p>
          </div>
          {hasErrorContext && (
            <div className="rounded-xl border border-accent-rose/30 bg-[var(--accent-rose-soft)]/50 p-3 text-xs">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-1.5 font-medium text-ink-primary">
                  <Bug className="h-3.5 w-3.5 text-accent-rose" /><span>{t("feedback.errorContextTitle")}</span>
                  {draft.errorCode && <Badge variant="danger">{draft.errorCode}</Badge>}
                </div>
                <button type="button" onClick={clearErrorContext} className="text-[11px] text-ink-muted hover:text-ink-primary">{t("common.clear")}</button>
              </div>
              <div className="mt-2 space-y-1 font-mono text-[11px] text-ink-secondary">
                {sourceLocation && (
                  <div className="flex items-center gap-1.5">
                    <FileCode2 className="h-3 w-3 text-accent-warm shrink-0" />
                    <span className="text-ink-muted">{t("feedback.sourceLocation")}:</span>
                    <span className="truncate text-ink-primary">{sourceLocation}</span>
                  </div>
                )}
                {draft.modulePath && <div className="truncate"><span className="text-ink-muted">{t("feedback.modulePath")}: </span>{draft.modulePath}</div>}
                {draft.runId && <div className="truncate"><span className="text-ink-muted">{t("feedback.runIdLabel")}: </span>{draft.runId}</div>}
              </div>
            </div>
          )}

          <div className="space-y-1.5">
            <label htmlFor="feedback-title-input" className="text-xs font-medium text-ink-primary">{t("feedback.titleLabel")}</label>
            <input id="feedback-title-input" type="text" value={draft.title}
              onChange={(e) => { updateDraft({ title: e.target.value }); if (validationError) setValidationError(null); }}
              placeholder={t("feedback.titlePlaceholder")}
              className="h-8 w-full rounded-lg border border-hairline bg-elevated px-3 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none" />
          </div>

          <div className="space-y-1.5">
            <label htmlFor="feedback-desc-input" className="text-xs font-medium text-ink-primary">{t("feedback.descriptionLabel")}</label>
            <textarea id="feedback-desc-input" rows={4} value={draft.description}
              onChange={(e) => { updateDraft({ description: e.target.value }); if (validationError) setValidationError(null); }}
              placeholder={t("feedback.descriptionPlaceholder")}
              className="w-full rounded-lg border border-hairline bg-elevated px-3 py-2 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none resize-y" />
          </div>

          <div className="space-y-1.5">
            <div className="text-xs font-medium text-ink-primary">{t("common.tags")}</div>
            <TagListInput tags={draft.tags} placeholder={t("feedback.tagPlaceholder")}
              onChange={(next) => updateDraft({ tags: [...new Set(next.map(normalizeFeedbackTag).filter((x): x is string => x !== null))] })} />
          </div>

          <div className="space-y-2 rounded-xl border border-hairline bg-subtle/30 p-3 text-xs">
            <label className="flex items-start gap-2 cursor-pointer select-none text-ink-primary">
              <input
                type="checkbox"
                checked={draft.uploadToGateway}
                onChange={(e) => updateDraft({ uploadToGateway: e.target.checked })}
                className="mt-0.5"
              />
              <span>{t("feedback.uploadToggle")}</span>
            </label>
            {draft.uploadToGateway && (
              <div className="space-y-1">
                <div className="flex items-center gap-1.5">
                  <label htmlFor="feedback-email-input" className="text-[11px] text-ink-secondary">{t("feedback.contactEmailLabel")}</label>
                  {accountSignedIn && (
                    <Badge data-testid="feedback-account-badge" variant={syncedEmail ? "emerald" : "neutral"} className="text-[9.5px]">
                      {t(syncedEmail ? "feedback.accountSynced" : "feedback.accountSignedInNoEmail")}
                    </Badge>
                  )}
                </div>
                <input
                  id="feedback-email-input"
                  type="email"
                  value={draft.contactEmail}
                  onChange={(e) => { updateDraft({ contactEmail: e.target.value }); if (validationError) setValidationError(null); }}
                  placeholder={t("feedback.contactEmailPlaceholder")}
                  className="h-8 w-full rounded-lg border border-hairline bg-elevated px-3 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none"
                />
              </div>
            )}
          </div>

          <div className="rounded-xl border border-hairline bg-subtle/40 p-3 text-xs">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5 font-medium text-ink-primary">
                <ShieldCheck className="h-3.5 w-3.5 text-accent-emerald" /><span>{t("feedback.diagPreviewTitle")}</span>
              </div>
              <button type="button" onClick={() => setPreviewExpanded((v) => !v)} className="inline-flex items-center gap-1 text-[11px] text-accent-cool hover:underline">
                {previewExpanded ? <ChevronDown className="h-3 w-3" /> : <ChevronRight className="h-3 w-3" />}
                {t(previewExpanded ? "feedback.hidePreview" : "feedback.showPreview")}
              </button>
            </div>
            <p className="mt-1 text-[11px] text-ink-muted">{t("feedback.diagPrivacyNotice")}</p>
            {previewExpanded && <pre className="mt-2 max-h-44 overflow-auto rounded-lg border border-hairline bg-surface p-2 font-mono text-[11px] text-ink-secondary">{diagnosticPreview}</pre>}
          </div>

          {(validationError || submitError != null) && (
            <InlineNotice tone="error">{validationError ?? describeErrorSummary(submitError, t)}</InlineNotice>
          )}

          <div className="flex justify-end">
            <Button variant="accent" size="md" disabled={submitting} onClick={() => void handleSubmit()}>
              {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              <span>{t(submitting ? "feedback.submitting" : "feedback.submitButton")}</span>
            </Button>
          </div>
        </div>
      ) : (
        <div className="space-y-3">
          <FilterSearchBar<"all" | FeedbackStatus>
            chips={[{ value: "all", label: t("common.all") }, ...FEEDBACK_STATUSES.map((st) => ({ value: st, label: t(`feedback.status.${st}`) }))]}
            activeChip={statusFilter} onChipChange={(st) => void setStatusFilter(st)}
            trailing={
              <input type="text" value={tagFilter} onChange={(e) => setTagFilter(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter" && !isImeComposing(e)) { e.preventDefault(); void loadReports({ tag: tagFilter }); } }}
                placeholder={t("feedback.filterTagPlaceholder")}
                className="ml-auto h-7 w-40 rounded-md border border-hairline bg-surface px-2 text-[11px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none" />
            } />

          {listError != null && <InlineNotice tone="error">{describeErrorSummary(listError, t)}</InlineNotice>}

          {loadingReports && reports.length === 0 ? (
            <div className="flex items-center justify-center gap-2 py-8 text-xs text-ink-muted">
              <Loader2 className="h-4 w-4 animate-spin" /><span>{t("common.refresh")}</span>
            </div>
          ) : reports.length === 0 ? (
            <div className="rounded-xl border border-dashed border-hairline px-4 py-8 text-center text-xs text-ink-muted">{t("feedback.emptyInbox")}</div>
          ) : (
            <div className="space-y-2.5">
              {reports.map((rep) => {
                const loc = formatErrorSourceLocation(rep.sourceFile, rep.sourceLine);
                const isExpanded = expandedDiagId === rep.id;
                return (
                  <div key={rep.id} data-feedback-id={rep.id} className="rounded-xl border border-hairline bg-surface p-3 text-xs space-y-2">
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0">
                        <div className="font-semibold text-ink-primary break-words">{rep.title}</div>
                        <div className="mt-1 flex flex-wrap items-center gap-1.5">
                          <Badge variant={STATUS_BADGE[rep.status]}>{t(`feedback.status.${rep.status}`)}</Badge>
                          {rep.remoteTicketId ? (
                            <Badge variant="emerald">{t("feedback.remoteSent", { ticketId: rep.remoteTicketId })}</Badge>
                          ) : rep.remoteStatus === "failed" ? (
                            <Badge variant="warm">{t("feedback.remoteFailed")}</Badge>
                          ) : (
                            <Badge variant="neutral">{t("feedback.remoteLocalOnly")}</Badge>
                          )}
                          {rep.errorCode && <Badge variant="danger">{rep.errorCode}</Badge>}
                          {loc && <span className="font-mono text-[10.5px] text-accent-warm">{loc}</span>}
                        </div>
                      </div>
                      <span className="shrink-0 font-mono text-[10px] text-ink-muted">{rep.createdAt.slice(0, 16).replace("T", " ")}</span>
                    </div>
                    {rep.description && <p className="text-ink-secondary whitespace-pre-wrap break-words">{rep.description}</p>}
                    {rep.remoteStatus === "failed" && rep.remoteError && (
                      <p role="alert" className="rounded-md border border-accent-rose/30 bg-[var(--accent-rose-soft)]/50 px-2 py-1 text-[11px] text-accent-rose break-words">
                        {rep.remoteError}
                      </p>
                    )}
                    {rep.tags.length > 0 && <div className="flex flex-wrap gap-1">{rep.tags.map((tag) => <Badge key={tag} variant="neutral">#{tag}</Badge>)}</div>}
                    <div className="flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-2">
                      <div className="flex items-center gap-1">
                        {FEEDBACK_STATUSES.map((st) => (
                          <button key={st} type="button" disabled={updatingId === rep.id || rep.status === st} onClick={() => void setReportStatus(rep.id, st)}
                            className={`rounded px-2 py-0.5 text-[10.5px] font-medium transition-colors ${
                              rep.status === st ? "bg-subtle text-ink-muted cursor-default" : "border border-hairline bg-elevated text-ink-secondary hover:text-ink-primary"
                            }`}>
                            {t(`feedback.status.${st}`)}
                          </button>
                        ))}
                      </div>
                      <div className="flex flex-wrap items-center gap-1.5">
                        {!rep.remoteTicketId && (
                          <button type="button" disabled={retryingId === rep.id} onClick={() => void retryUpload(rep.id)}
                            className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-accent-warm hover:bg-subtle disabled:opacity-50">
                            {retryingId === rep.id ? <Loader2 className="h-3 w-3 animate-spin" /> : <Send className="h-3 w-3" />}
                            {t(retryingId === rep.id
                              ? "feedback.retryingUpload"
                              : rep.remoteStatus === "failed"
                                ? "feedback.retryUpload"
                                : "feedback.uploadNow")}
                          </button>
                        )}
                        <button type="button" onClick={() => void handleCopyDiag(`${rep.id}-md`, formatIssueFixBundle(rep))}
                          className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-ink-secondary hover:bg-subtle hover:text-ink-primary">
                          {copiedId === `${rep.id}-md` ? <Check className="h-3 w-3 text-accent-emerald" /> : <Copy className="h-3 w-3" />}
                          {t(copiedId === `${rep.id}-md` ? "common.copied" : "feedback.copyIssueBundle")}
                        </button>
                        <button type="button" onClick={() => setExpandedDiagId(isExpanded ? null : rep.id)} className="text-[11px] text-accent-cool hover:underline">
                          {t("feedback.inspectDiagnostics")}
                        </button>
                        <button type="button" onClick={() => void handleCopyDiag(rep.id, rep.diagnosticsJson)}
                          className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-ink-secondary hover:bg-subtle hover:text-ink-primary">
                          {copiedId === rep.id ? <Check className="h-3 w-3 text-accent-emerald" /> : <Copy className="h-3 w-3" />}
                          {t(copiedId === rep.id ? "common.copied" : "feedback.copyDiagnostics")}
                        </button>
                        <button
                          type="button"
                          data-testid={`feedback-delete-${rep.id}`}
                          disabled={deletingId === rep.id}
                          onClick={() => setPendingDeleteReport(rep)}
                          className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-accent-rose hover:bg-[var(--accent-rose-soft)] disabled:opacity-50"
                        >
                          <Trash2 className="h-3 w-3" />
                          {t("common.delete")}
                        </button>
                      </div>
                    </div>
                    {isExpanded && <pre className="max-h-40 overflow-auto rounded-lg border border-hairline bg-elevated p-2 font-mono text-[10.5px] text-ink-secondary">{rep.diagnosticsJson}</pre>}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}

      <ConfirmDeleteModal
        open={pendingDeleteReport !== null}
        title={t("feedback.deleteConfirmTitle")}
        description={pendingDeleteReport?.title}
        busy={deletingId !== null}
        onCancel={() => setPendingDeleteReport(null)}
        onConfirm={() => {
          const target = pendingDeleteReport;
          if (!target) return;
          void removeReport(target.id).then((ok) => {
            if (ok) setPendingDeleteReport(null);
          });
        }}
      />
    </EntityDrawer>
  );
}

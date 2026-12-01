import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Bug,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  FileCode2,
  Loader2,
  Plus,
  RefreshCw,
  ShieldCheck,
  Tag,
  X,
} from "lucide-react";
import type { FeedbackStatus } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button, Drawer } from "@/ui/primitives";
import { copyToClipboard } from "@/ui/utils";
import {
  buildRedactedDiagnosticPreview,
  formatErrorSourceLocation,
  useFeedbackStore,
} from "@/features/feedback/store";

const FEEDBACK_STATUSES: FeedbackStatus[] = ["open", "triaged", "resolved"];

function statusBadgeVariant(
  status: FeedbackStatus,
): "danger" | "warm" | "emerald" {
  switch (status) {
    case "open":
      return "danger";
    case "triaged":
      return "warm";
    case "resolved":
      return "emerald";
  }
}

export function FeedbackDrawer({
  open,
  onClose,
  embedded = false,
}: {
  open: boolean;
  onClose: () => void;
  embedded?: boolean;
}) {
  const { t: tg } = useI18n();
  const {
    activeTab,
    draft,
    submitting,
    submitError,
    lastSubmittedId,
    reports,
    loadingReports,
    listError,
    statusFilter,
    tagFilter,
    updatingId,
    setActiveTab,
    updateDraft,
    addDraftTag,
    removeDraftTag,
    clearErrorContext,
    setStatusFilter,
    setTagFilter,
    loadReports,
    submit,
    setReportStatus,
  } = useFeedbackStore();

  const [tagInput, setTagInput] = useState("");
  const [validationError, setValidationError] = useState<string | null>(null);
  const [previewExpanded, setPreviewExpanded] = useState(false);
  const [expandedDiagId, setExpandedDiagId] = useState<string | null>(null);
  const [copiedId, setCopiedId] = useState<string | null>(null);

  const sourceLocation = formatErrorSourceLocation(
    draft.sourceFile,
    draft.sourceLine,
  );
  const hasErrorContext = Boolean(
    draft.errorCode || sourceLocation || draft.modulePath || draft.runId,
  );

  const diagnosticPreview = useMemo(
    () => buildRedactedDiagnosticPreview(draft),
    [draft],
  );

  const handleAddTag = () => {
    if (!tagInput.trim()) return;
    addDraftTag(tagInput);
    setTagInput("");
  };

  const handleSubmit = async () => {
    if (!draft.title.trim()) {
      setValidationError(tg("feedback.validationTitleRequired"));
      return;
    }
    if (!draft.description.trim()) {
      setValidationError(tg("feedback.validationDescRequired"));
      return;
    }
    setValidationError(null);
    await submit();
  };

  const handleCopyDiag = async (id: string, jsonText: string) => {
    if (await copyToClipboard(jsonText)) {
      setCopiedId(id);
      setTimeout(
        () => setCopiedId((curr) => (curr === id ? null : curr)),
        1500,
      );
    }
  };

  useEffect(() => {
    if (open) void loadReports();
  }, [open, loadReports]);

  const body = (
    <div className="flex flex-col gap-3.5">
        {/* Tabs */}
        <div className="flex items-center justify-between gap-2 border-b border-hairline pb-2.5">
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={() => setActiveTab("compose")}
              className={`rounded-lg px-3 py-1.5 text-xs font-medium transition-colors ${
                activeTab === "compose"
                  ? "bg-[var(--accent-warm-soft)] text-accent-warm border border-accent-warm/40"
                  : "text-ink-secondary hover:bg-subtle hover:text-ink-primary border border-transparent"
              }`}
            >
              {tg("feedback.tabCompose")}
            </button>
            <button
              type="button"
              onClick={() => {
                setActiveTab("inbox");
                void loadReports();
              }}
              className={`rounded-lg px-3 py-1.5 text-xs font-medium transition-colors ${
                activeTab === "inbox"
                  ? "bg-[var(--accent-warm-soft)] text-accent-warm border border-accent-warm/40"
                  : "text-ink-secondary hover:bg-subtle hover:text-ink-primary border border-transparent"
              }`}
            >
              {tg("feedback.tabInbox", { count: reports.length })}
            </button>
          </div>
          {activeTab === "inbox" && (
            <Button
              size="xs"
              variant="outline"
              disabled={loadingReports}
              onClick={() => void loadReports()}
            >
              <RefreshCw
                className={
                  loadingReports ? "h-3 w-3 animate-spin" : "h-3 w-3"
                }
              />
              {tg("feedback.refresh")}
            </Button>
          )}
        </div>

        {activeTab === "compose" ? (
          <div className="space-y-3">
            {lastSubmittedId && (
              <div
                role="status"
                className="flex items-center gap-2 rounded-xl border border-accent-emerald/35 bg-[var(--accent-emerald-soft)] px-3 py-2 text-xs text-accent-emerald"
              >
                <CheckCircle2 className="h-4 w-4 shrink-0" />
                <span>
                  {tg("feedback.submittedBanner", { id: lastSubmittedId })}
                </span>
              </div>
            )}

            {hasErrorContext && (
              <div className="rounded-xl border border-accent-rose/30 bg-[var(--accent-rose-soft)]/50 p-3 text-xs">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5 font-medium text-ink-primary">
                    <Bug className="h-3.5 w-3.5 text-accent-rose" />
                    <span>{tg("feedback.errorContextTitle")}</span>
                    {draft.errorCode && (
                      <Badge variant="danger">{draft.errorCode}</Badge>
                    )}
                  </div>
                  <button
                    type="button"
                    onClick={clearErrorContext}
                    className="text-[11px] text-ink-muted hover:text-ink-primary"
                  >
                    {tg("feedback.clearErrorContext")}
                  </button>
                </div>
                <div className="mt-2 space-y-1 font-mono text-[11px] text-ink-secondary">
                  {sourceLocation && (
                    <div className="flex items-center gap-1.5">
                      <FileCode2 className="h-3 w-3 text-accent-warm shrink-0" />
                      <span className="text-ink-muted">
                        {tg("feedback.sourceLocation")}:
                      </span>
                      <span className="truncate text-ink-primary">
                        {sourceLocation}
                      </span>
                    </div>
                  )}
                  {draft.modulePath && (
                    <div className="truncate">
                      <span className="text-ink-muted">
                        {tg("feedback.modulePath")}:{" "}
                      </span>
                      <span>{draft.modulePath}</span>
                    </div>
                  )}
                  {draft.runId && (
                    <div className="truncate">
                      <span className="text-ink-muted">
                        {tg("feedback.runIdLabel")}:{" "}
                      </span>
                      <span>{draft.runId}</span>
                    </div>
                  )}
                </div>
              </div>
            )}

            <div className="space-y-1.5">
              <label
                htmlFor="feedback-title-input"
                className="text-xs font-medium text-ink-primary"
              >
                {tg("feedback.titleLabel")}
              </label>
              <input
                id="feedback-title-input"
                type="text"
                value={draft.title}
                onChange={(e) => {
                  updateDraft({ title: e.target.value });
                  if (validationError) setValidationError(null);
                }}
                placeholder={tg("feedback.titlePlaceholder")}
                className="h-8 w-full rounded-lg border border-hairline bg-elevated px-3 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none"
              />
            </div>

            <div className="space-y-1.5">
              <label
                htmlFor="feedback-desc-input"
                className="text-xs font-medium text-ink-primary"
              >
                {tg("feedback.descriptionLabel")}
              </label>
              <textarea
                id="feedback-desc-input"
                rows={4}
                value={draft.description}
                onChange={(e) => {
                  updateDraft({ description: e.target.value });
                  if (validationError) setValidationError(null);
                }}
                placeholder={tg("feedback.descriptionPlaceholder")}
                className="w-full rounded-lg border border-hairline bg-elevated px-3 py-2 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none resize-y"
              />
            </div>

            {/* Tags input with IME guard */}
            <div className="space-y-1.5">
              <label
                htmlFor="feedback-tag-input"
                className="flex items-center gap-1.5 text-xs font-medium text-ink-primary"
              >
                <Tag className="h-3 w-3 text-ink-muted" />
                <span>{tg("feedback.tagsLabel")}</span>
              </label>
              <div className="flex items-center gap-1.5">
                <input
                  id="feedback-tag-input"
                  type="text"
                  value={tagInput}
                  onChange={(e) => setTagInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !isImeComposing(e)) {
                      e.preventDefault();
                      handleAddTag();
                    }
                  }}
                  placeholder={tg("feedback.tagPlaceholder")}
                  className="h-8 flex-1 rounded-lg border border-hairline bg-elevated px-2.5 text-xs text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none"
                />
                <Button
                  size="sm"
                  variant="outline"
                  onClick={handleAddTag}
                  disabled={!tagInput.trim()}
                >
                  <Plus className="h-3 w-3" />
                  {tg("feedback.addTag")}
                </Button>
              </div>
              {draft.tags.length > 0 && (
                <div className="flex flex-wrap gap-1.5 pt-1">
                  {draft.tags.map((tag) => (
                    <Badge key={tag} variant="neutral" className="gap-1">
                      <span>#{tag}</span>
                      <button
                        type="button"
                        onClick={() => removeDraftTag(tag)}
                        aria-label={`Remove ${tag}`}
                        className="hover:text-ink-primary"
                      >
                        <X className="h-2.5 w-2.5" />
                      </button>
                    </Badge>
                  ))}
                </div>
              )}
            </div>

            {/* Redacted Diagnostic Package Preview */}
            <div className="rounded-xl border border-hairline bg-subtle/40 p-3 text-xs">
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-1.5 font-medium text-ink-primary">
                  <ShieldCheck className="h-3.5 w-3.5 text-accent-emerald" />
                  <span>{tg("feedback.diagPreviewTitle")}</span>
                </div>
                <button
                  type="button"
                  onClick={() => setPreviewExpanded((v) => !v)}
                  className="inline-flex items-center gap-1 text-[11px] text-accent-cool hover:underline"
                >
                  {previewExpanded ? (
                    <ChevronDown className="h-3 w-3" />
                  ) : (
                    <ChevronRight className="h-3 w-3" />
                  )}
                  {previewExpanded
                    ? tg("feedback.hidePreview")
                    : tg("feedback.showPreview")}
                </button>
              </div>
              <p className="mt-1 text-[11px] text-ink-muted">
                {tg("feedback.diagPrivacyNotice")}
              </p>
              {previewExpanded && (
                <pre className="mt-2 max-h-44 overflow-auto rounded-lg border border-hairline bg-surface p-2 font-mono text-[11px] text-ink-secondary">
                  {diagnosticPreview}
                </pre>
              )}
            </div>

            {(validationError || submitError) && (
              <div
                role="alert"
                className="flex items-start gap-2 rounded-xl border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-3 py-2 text-xs text-accent-rose"
              >
                <AlertTriangle className="h-3.5 w-3.5 mt-0.5 shrink-0" />
                <span>{validationError ?? submitError}</span>
              </div>
            )}

            <div className="flex justify-end">
              <Button
                variant="accent"
                size="md"
                disabled={submitting}
                onClick={() => void handleSubmit()}
              >
                {submitting ? (
                  <>
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    <span>{tg("feedback.submitting")}</span>
                  </>
                ) : (
                  <span>{tg("feedback.submitButton")}</span>
                )}
              </Button>
            </div>
          </div>
        ) : (
          <div className="space-y-3">
            {/* Inbox Filters */}
            <div className="flex flex-wrap items-center gap-1.5">
              <button
                type="button"
                onClick={() => void setStatusFilter("all")}
                className={`rounded-md border px-2 py-0.5 text-[11px] font-medium transition-colors ${
                  statusFilter === "all"
                    ? "border-accent-warm/50 bg-[var(--accent-warm-soft)] text-accent-warm"
                    : "border-hairline bg-surface text-ink-secondary"
                }`}
              >
                {tg("feedback.filterAll")}
              </button>
              {FEEDBACK_STATUSES.map((st) => (
                <button
                  key={st}
                  type="button"
                  onClick={() => void setStatusFilter(st)}
                  className={`rounded-md border px-2 py-0.5 text-[11px] font-medium transition-colors ${
                    statusFilter === st
                      ? "border-accent-warm/50 bg-[var(--accent-warm-soft)] text-accent-warm"
                      : "border-hairline bg-surface text-ink-secondary"
                  }`}
                >
                  {tg(`feedback.status.${st}`)}
                </button>
              ))}
              <input
                type="text"
                value={tagFilter}
                onChange={(e) => setTagFilter(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !isImeComposing(e)) {
                    e.preventDefault();
                    void loadReports({ tag: tagFilter });
                  }
                }}
                placeholder={tg("feedback.filterTagPlaceholder")}
                className="ml-auto h-6 w-36 rounded-md border border-hairline bg-surface px-2 text-[11px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm focus:outline-none"
              />
            </div>

            {listError && (
              <div
                role="alert"
                className="rounded-lg border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-3 py-2 text-xs text-accent-rose"
              >
                {listError}
              </div>
            )}

            {loadingReports && reports.length === 0 ? (
              <div className="flex items-center justify-center gap-2 py-8 text-xs text-ink-muted">
                <Loader2 className="h-4 w-4 animate-spin" />
                <span>{tg("feedback.refresh")}</span>
              </div>
            ) : reports.length === 0 ? (
              <div className="rounded-xl border border-dashed border-hairline px-4 py-8 text-center text-xs text-ink-muted">
                {tg("feedback.emptyInbox")}
              </div>
            ) : (
              <div className="space-y-2.5">
                {reports.map((rep) => {
                  const loc = formatErrorSourceLocation(
                    rep.sourceFile,
                    rep.sourceLine,
                  );
                  const isExpanded = expandedDiagId === rep.id;
                  return (
                    <div
                      key={rep.id}
                      data-feedback-id={rep.id}
                      className="rounded-xl border border-hairline bg-surface p-3 text-xs space-y-2"
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0">
                          <div className="font-semibold text-ink-primary break-words">
                            {rep.title}
                          </div>
                          <div className="mt-1 flex flex-wrap items-center gap-1.5">
                            <Badge variant={statusBadgeVariant(rep.status)}>
                              {tg(`feedback.status.${rep.status}`)}
                            </Badge>
                            {rep.errorCode && (
                              <Badge variant="danger">{rep.errorCode}</Badge>
                            )}
                            {loc && (
                              <span className="font-mono text-[10.5px] text-accent-warm">
                                {loc}
                              </span>
                            )}
                          </div>
                        </div>
                        <span className="shrink-0 font-mono text-[10px] text-ink-muted">
                          {rep.createdAt.slice(0, 16).replace("T", " ")}
                        </span>
                      </div>

                      {rep.description && (
                        <p className="text-ink-secondary whitespace-pre-wrap break-words">
                          {rep.description}
                        </p>
                      )}

                      {rep.tags.length > 0 && (
                        <div className="flex flex-wrap gap-1">
                          {rep.tags.map((tag) => (
                            <Badge key={tag} variant="neutral">
                              #{tag}
                            </Badge>
                          ))}
                        </div>
                      )}

                      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-hairline pt-2">
                        <div className="flex items-center gap-1">
                          {FEEDBACK_STATUSES.map((st) => (
                            <button
                              key={st}
                              type="button"
                              disabled={
                                updatingId === rep.id || rep.status === st
                              }
                              onClick={() => void setReportStatus(rep.id, st)}
                              className={`rounded px-2 py-0.5 text-[10.5px] font-medium transition-colors ${
                                rep.status === st
                                  ? "bg-subtle text-ink-muted cursor-default"
                                  : "border border-hairline bg-elevated text-ink-secondary hover:text-ink-primary"
                              }`}
                            >
                              {tg(`feedback.status.${st}`)}
                            </button>
                          ))}
                        </div>

                        <div className="flex items-center gap-1.5">
                          <button
                            type="button"
                            onClick={() =>
                              setExpandedDiagId(isExpanded ? null : rep.id)
                            }
                            className="text-[11px] text-accent-cool hover:underline"
                          >
                            {tg("feedback.inspectDiagnostics")}
                          </button>
                          <button
                            type="button"
                            onClick={() =>
                              void handleCopyDiag(rep.id, rep.diagnosticsJson)
                            }
                            className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] text-ink-secondary hover:bg-subtle hover:text-ink-primary"
                          >
                            {copiedId === rep.id ? (
                              <Check className="h-3 w-3 text-accent-emerald" />
                            ) : (
                              <Copy className="h-3 w-3" />
                            )}
                            {copiedId === rep.id
                              ? tg("feedback.copied")
                              : tg("feedback.copyDiagnostics")}
                          </button>
                        </div>
                      </div>

                      {isExpanded && (
                        <pre className="max-h-40 overflow-auto rounded-lg border border-hairline bg-elevated p-2 font-mono text-[10.5px] text-ink-secondary">
                          {rep.diagnosticsJson}
                        </pre>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        )}
    </div>
  );

  if (embedded) return body;

  return (
    <Drawer
      open={open}
      onClose={onClose}
      title={tg("feedback.title")}
      subtitle={tg("feedback.subtitle")}
      widthClass="w-full sm:w-[560px]"
    >
      {body}
    </Drawer>
  );
}

import { useEffect, useMemo, useState, type ReactNode } from "react";
import {
  AlertCircle,
  Check,
  FileDiff,
  GitBranch,
  History,
  Info,
  Loader2,
  RefreshCw,
  RotateCcw,
  Send,
} from "lucide-react";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { Badge, Button, SegmentedControl } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { CommitFooter } from "@/features/review/CommitFooter";
import { DiffFileBlock } from "@/features/review/DiffFileBlock";
import { reviewAnnotationKey, useReviewStore } from "@/features/review/store";
import {
  formatReviewAnnotationsMessage,
  resolveEffectiveCheckpointId,
  type ReviewAnnotation,
  type ReviewDiffScope,
} from "@/features/review/types";

const NO_ANNOTATIONS: ReviewAnnotation[] = [];

export interface ReviewPaneProps {
  visible: boolean;
  conversationId: string | null;
  workspaceCwd: string | null;
  onSendAnnotations: (formattedMessage: string) => void;
  onWorkspaceMutated?: () => void;
  /** The app's single "Initialize Git" action (owned by the workspace store); rejects on failure. */
  onInitGit: (conversationId: string) => Promise<void>;
  footerSlot?: ReactNode;
}

export function ReviewPane({
  visible,
  conversationId,
  workspaceCwd,
  onSendAnnotations,
  onWorkspaceMutated,
  onInitGit,
  footerSlot,
}: ReviewPaneProps) {
  const { t } = useI18n();
  const scope = useReviewStore((s) => s.scope);
  const selectedCheckpointId = useReviewStore((s) => s.selectedCheckpointId);
  const diff = useReviewStore((s) => s.diff);
  const checkpoints = useReviewStore((s) => s.checkpoints);
  const annotationKey =
    conversationId && workspaceCwd ? reviewAnnotationKey(conversationId, workspaceCwd) : null;
  const annotations = useReviewStore((s) =>
    annotationKey ? (s.annotationsByKey[annotationKey] ?? NO_ANNOTATIONS) : NO_ANNOTATIONS,
  );
  const loading = useReviewStore((s) => s.loading);
  const mutating = useReviewStore((s) => s.mutating);
  const error = useReviewStore((s) => s.error);
  const [initGitFailure, setInitGitFailure] = useState<{ error: unknown } | null>(null);
  const [initializingGit, setInitializingGit] = useState(false);
  const shownFailure = initGitFailure ?? (error ? { error } : null);
  const errorView = shownFailure ? describeAppError(shownFailure.error, t) : null;
  const notice = useReviewStore((s) => s.notice);
  const setScope = useReviewStore((s) => s.setScope);
  const setSelectedCheckpointId = useReviewStore((s) => s.setSelectedCheckpointId);
  const refresh = useReviewStore((s) => s.refresh);
  const addAnnotationFor = useReviewStore((s) => s.addAnnotation);
  const removeAnnotationFor = useReviewStore((s) => s.removeAnnotation);
  const clearAnnotationsFor = useReviewStore((s) => s.clearAnnotations);
  const addAnnotation = (annotation: Omit<ReviewAnnotation, "id">) => {
    if (annotationKey) addAnnotationFor(annotationKey, annotation);
  };
  const removeAnnotation = (id: string) => {
    if (annotationKey) removeAnnotationFor(annotationKey, id);
  };
  const revertFile = useReviewStore((s) => s.revertFile);
  const rollbackToCheckpoint = useReviewStore((s) => s.rollbackToCheckpoint);

  const [truncateConversation, setTruncateConversation] = useState(false);
  const [confirmRollback, setConfirmRollback] = useState(false);

  useEffect(() => {
    if (!visible || !conversationId || !workspaceCwd) return;
    void refresh(conversationId);
  }, [visible, conversationId, workspaceCwd, refresh]);

  const effectiveCheckpointId = useMemo(
    () =>
      resolveEffectiveCheckpointId(scope, checkpoints, selectedCheckpointId),
    [scope, checkpoints, selectedCheckpointId],
  );

  const totals = useMemo(() => {
    const files = diff?.files ?? [];
    let additions = 0;
    let deletions = 0;
    for (const f of files) {
      additions += f.additions;
      deletions += f.deletions;
    }
    return { filesCount: files.length, additions, deletions };
  }, [diff]);

  const handleScopeChange = (next: ReviewDiffScope) => {
    setScope(next);
    setConfirmRollback(false);
    if (conversationId && workspaceCwd) {
      void refresh(conversationId, next);
    }
  };

  const handleCheckpointSelect = (cpId: string) => {
    const normalized = cpId || null;
    setSelectedCheckpointId(normalized);
    setConfirmRollback(false);
    if (conversationId && workspaceCwd && scope === "this_turn") {
      void refresh(conversationId, "this_turn", normalized);
    }
  };

  const handleSendToAgent = () => {
    const formatted = formatReviewAnnotationsMessage(annotations);
    if (!formatted) return;
    onSendAnnotations(formatted);
    if (annotationKey) clearAnnotationsFor(annotationKey);
  };

  const handleInitGit = async () => {
    if (!conversationId) return;
    setInitGitFailure(null);
    setInitializingGit(true);
    try {
      await onInitGit(conversationId);
    } catch (err) {
      setInitGitFailure({ error: err });
      return;
    } finally {
      setInitializingGit(false);
    }
    await refresh(conversationId);
    onWorkspaceMutated?.();
  };

  const handleRevertFile = async (filePath: string) => {
    if (!conversationId || !effectiveCheckpointId) return;
    const ok = await revertFile(conversationId, effectiveCheckpointId, filePath);
    if (ok) onWorkspaceMutated?.();
  };

  const handleConfirmRollback = async () => {
    if (!conversationId || !effectiveCheckpointId) return;
    const ok = await rollbackToCheckpoint(
      conversationId,
      effectiveCheckpointId,
      truncateConversation,
    );
    if (ok) {
      setConfirmRollback(false);
      onWorkspaceMutated?.();
    }
  };

  return (
    <div
      data-testid="review-pane"
      className="h-full w-full flex flex-col bg-surface"
    >
      {/* Top Controls */}
      <div className="shrink-0 px-3 py-2.5 border-b border-hairline space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <SegmentedControl<ReviewDiffScope>
            size="xs"
            value={scope}
            onChange={handleScopeChange}
            options={[
              { value: "this_turn", label: t("review.scopeThisTurn") },
              { value: "conversation", label: t("review.scopeConversation") },
            ]}
          />

          <div className="flex items-center gap-1.5">
            {annotations.length > 0 && (
              <Button
                type="button"
                variant="accent"
                size="sm"
                data-testid="review-send-annotations"
                onClick={handleSendToAgent}
              >
                <Send className="h-3.5 w-3.5" />
                <span>
                  {t("review.sendToAgent", { count: annotations.length })}
                </span>
              </Button>
            )}
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={!conversationId || !workspaceCwd || loading || mutating}
              onClick={() => {
                if (conversationId && workspaceCwd) {
                  void refresh(conversationId);
                }
              }}
            >
              <RefreshCw
                className={cn("h-3.5 w-3.5", loading && "animate-spin")}
              />
              <span>{t("review.refresh")}</span>
            </Button>
          </div>
        </div>

        {/* Checkpoint selector (this_turn only) & Rollback controls */}
        {workspaceCwd && diff?.isGitRepo && checkpoints.length > 0 && (
          <div className="flex flex-wrap items-center justify-between gap-2 text-[12px]">
            {scope === "this_turn" ? (
              <div className="flex items-center gap-1.5 min-w-0 flex-1">
                <History className="h-3.5 w-3.5 text-ink-muted shrink-0" />
                <select
                  aria-label={t("review.selectCheckpoint")}
                  value={selectedCheckpointId ?? ""}
                  onChange={(e) => handleCheckpointSelect(e.target.value)}
                  className="min-w-0 flex-1 max-w-[240px] h-7 rounded-md border border-hairline bg-elevated px-2 text-[11.5px] text-ink-primary focus:border-accent-warm/50 focus:outline-none"
                >
                  <option value="">{t("review.latestTurnCheckpoint")}</option>
                  {checkpoints.map((cp) => (
                    <option key={cp.id} value={cp.id}>
                      {cp.label} ({cp.snapshotRef.slice(0, 7)})
                    </option>
                  ))}
                </select>
              </div>
            ) : (
              <div className="flex items-center gap-1.5 min-w-0 text-[11.5px] text-ink-muted">
                <History className="h-3.5 w-3.5 shrink-0" />
                <span>{t("review.scopeConversation")}</span>
              </div>
            )}

            {effectiveCheckpointId && (
              <div className="flex items-center gap-1.5">
                {confirmRollback ? (
                  <>
                    <label className="flex items-center gap-1 text-[11px] text-ink-secondary cursor-pointer">
                      <input
                        type="checkbox"
                        checked={truncateConversation}
                        onChange={(e) => setTruncateConversation(e.target.checked)}
                        className="rounded border-hairline"
                      />
                      <span>{t("review.alsoTruncateChat")}</span>
                    </label>
                    <Button
                      type="button"
                      variant="danger"
                      size="sm"
                      data-testid="review-confirm-rollback"
                      disabled={mutating}
                      onClick={() => void handleConfirmRollback()}
                    >
                      {t("review.confirmRollback")}
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      disabled={mutating}
                      onClick={() => setConfirmRollback(false)}
                    >
                      {t("common.cancel")}
                    </Button>
                  </>
                ) : (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    data-testid="review-rollback-button"
                    disabled={mutating}
                    onClick={() => setConfirmRollback(true)}
                  >
                    <RotateCcw className="h-3.5 w-3.5" />
                    <span>{t("review.rollbackToTurn")}</span>
                  </Button>
                )}
              </div>
            )}
          </div>
        )}

        {/* Diff summary badges */}
        {workspaceCwd && diff?.isGitRepo && (
          <div className="flex flex-wrap items-center gap-1.5">
            <Badge variant="neutral">
              {t("review.filesChanged", { count: totals.filesCount })}
            </Badge>
            <Badge variant="emerald" className="font-mono">
              +{totals.additions}
            </Badge>
            <Badge variant="danger" className="font-mono">
              -{totals.deletions}
            </Badge>
          </div>
        )}
      </div>

      {/* Main Scrollable Diff Area */}
      <div className="flex-1 min-h-0 overflow-y-auto p-3 space-y-3">
        {errorView && (
          <div
            data-testid="review-error"
            className="flex items-center gap-2 rounded-lg border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-3 py-2 text-[12px] text-accent-rose"
          >
            <AlertCircle className="h-4 w-4 shrink-0" />
            <span className="break-words">{errorView.summary} {errorView.nextStep}</span>
          </div>
        )}

        {notice && (
          <div
            data-testid="review-notice"
            className="flex items-center gap-2 rounded-lg border border-accent-emerald/35 bg-[var(--accent-emerald-soft)] px-3 py-2 text-[12px] text-accent-emerald"
          >
            <Check className="h-4 w-4 shrink-0" />
            <span className="break-words">{notice}</span>
          </div>
        )}

        {diff?.notice && (
          <div className="flex items-center gap-2 rounded-lg border border-hairline bg-elevated/60 px-3 py-2 text-[12px] text-ink-secondary">
            <Info className="h-4 w-4 shrink-0 text-accent-cool" />
            <span>{diff.notice}</span>
          </div>
        )}

        {!workspaceCwd ? (
          <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-10 text-center space-y-1.5">
            <FileDiff className="h-6 w-6 mx-auto text-ink-muted" />
            <div className="text-[13px] font-medium text-ink-primary">
              {t("review.noWorkspaceTitle")}
            </div>
            <div className="text-[12px] text-ink-muted">
              {t("review.noWorkspaceBody")}
            </div>
          </div>
        ) : loading && !diff ? (
          <div className="flex items-center justify-center py-12 text-ink-muted">
            <Loader2 className="h-5 w-5 animate-spin" />
          </div>
        ) : diff && !diff.isGitRepo ? (
          <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-10 text-center space-y-1.5">
            <FileDiff className="h-6 w-6 mx-auto text-ink-muted" />
            <div className="text-[13px] font-medium text-ink-primary">
              {t("review.notGitTitle")}
            </div>
            <div className="text-[12px] text-ink-muted">
              {t("review.notGitBody")}
            </div>
            <Button
              type="button"
              variant="outline"
              size="sm"
              data-testid="review-init-git"
              disabled={mutating || initializingGit || !conversationId}
              onClick={() => void handleInitGit()}
            >
              <GitBranch className="h-3.5 w-3.5" />
              <span>{t("files.initGit")}</span>
            </Button>
          </div>
        ) : !diff || diff.files.length === 0 ? (
          <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-10 text-center space-y-1.5">
            <FileDiff className="h-6 w-6 mx-auto text-ink-muted" />
            <div className="text-[13px] font-medium text-ink-primary">
              {t("review.emptyDiffTitle")}
            </div>
            <div className="text-[12px] text-ink-muted">
              {t("review.emptyDiffBody")}
            </div>
          </div>
        ) : (
          diff.files.map((file) => (
            <DiffFileBlock
              key={file.path}
              file={file}
              annotations={annotations}
              canRevert={Boolean(effectiveCheckpointId)}
              mutating={mutating}
              onAddAnnotation={addAnnotation}
              onRemoveAnnotation={removeAnnotation}
              onRevertFile={(path) => void handleRevertFile(path)}
            />
          ))
        )}
      </div>

      {/* Commit & Push Footer (R10 + R16 pre_commit) */}
      {footerSlot ?? (
        <CommitFooter
          conversationId={conversationId}
          isGitRepo={Boolean(workspaceCwd && diff?.isGitRepo)}
          files={diff?.files ?? []}
          onCommitted={() => {
            if (conversationId) {
              void refresh(conversationId);
            }
            onWorkspaceMutated?.();
          }}
        />
      )}
    </div>
  );
}

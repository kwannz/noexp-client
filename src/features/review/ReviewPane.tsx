/**
 * 职责：统一的右侧工作区变更审阅面板（整合结构化 Diff、行内批注、行级草稿引用、检查点创建与双步回滚、工作区钩子审批及 Git 提交推送）。
 * 边界与依赖：依赖 `./{CommitFooter,DiffFileBlock,store,types}`、`@/core/{errors,i18n}` 与 `@/ui/{ime,primitives,utils}`，零跨 `features/` 依赖。
 * 核心不变量/约束：未绑定、加载中或读取失败绝不伪造“0 个变更”空态；跨任务切换严格丢弃已读反馈并隔离未读错误。
 */
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  AlertCircle,
  AlertTriangle,
  BookmarkPlus,
  Check,
  FileDiff,
  GitBranch,
  GitCommitHorizontal,
  History,
  Info,
  Loader2,
  RefreshCw,
  RotateCcw,
  Send,
  ShieldAlert,
  ShieldCheck,
  Terminal,
  Webhook,
} from "lucide-react";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button, SegmentedControl } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { CommitFooter } from "@/features/review/CommitFooter";
import { DiffFileBlock } from "@/features/review/DiffFileBlock";
import { reviewAnnotationKey, useReviewStore, type ReviewFeedback } from "@/features/review/store";
import {
  formatReviewAnnotationsMessage,
  resolveEffectiveCheckpointId,
  type ReviewAnnotation,
  type ReviewDiffScope,
} from "@/features/review/types";

const NO_ANNOTATIONS: ReviewAnnotation[] = [];
const NO_CHECKPOINTS: ReturnType<typeof useReviewStore.getState>["checkpoints"] = [];
const NO_HOOKS: ReturnType<typeof useReviewStore.getState>["hooks"] = [];

type ReviewSubTab = "changes" | "checkpoints" | "hooks";

export interface ReviewPaneProps {
  visible: boolean;
  conversationId: string | null;
  workspaceCwd: string | null;
  onSendAnnotations: (formattedMessage: string) => void;
  onWorkspaceMutated?: () => void;
  onInitGit?: (conversationId: string) => Promise<void>;
  onQuote?: (quote: string) => void;
  footerSlot?: ReactNode;
}

export function ReviewPane({
  visible,
  conversationId,
  workspaceCwd,
  onSendAnnotations,
  onWorkspaceMutated,
  onInitGit,
  onQuote,
  footerSlot,
}: ReviewPaneProps) {
  const { t } = useI18n();
  const {
    scope,
    selectedCheckpointId,
    loading,
    mutating,
    setScope,
    setSelectedCheckpointId,
    refresh,
    clearFeedback,
    addAnnotation: addAnnotationFor,
    removeAnnotation: removeAnnotationFor,
    clearAnnotations: clearAnnotationsFor,
    revertFile,
    rollbackToCheckpoint,
    createCheckpoint,
    approveHooks,
  } = useReviewStore();

  const ownsResults = useReviewStore((s) => Boolean(workspaceCwd) && s.owner !== null && s.owner === conversationId);
  const storedDiff = useReviewStore((s) => s.diff);
  const storedCheckpoints = useReviewStore((s) => s.checkpoints);
  const storedHooks = useReviewStore((s) => s.hooks);
  const storedRevisions = useReviewStore((s) => s.revisionsByPath);
  const storedError = useReviewStore((s) => s.error);
  const feedback = useReviewStore((s) => (workspaceCwd && conversationId ? s.feedback[conversationId] ?? null : null));

  const diff = ownsResults ? storedDiff : null;
  const checkpoints = ownsResults ? storedCheckpoints : NO_CHECKPOINTS;
  const hooks = ownsResults ? storedHooks : NO_HOOKS;
  const revisionsByPath = ownsResults ? storedRevisions : {};
  const error = (ownsResults ? storedError : null) ?? feedback?.error ?? null;
  const annotationKey = conversationId && workspaceCwd ? reviewAnnotationKey(conversationId, workspaceCwd) : null;
  const annotations = useReviewStore((s) => (annotationKey ? s.annotationsByKey[annotationKey] ?? NO_ANNOTATIONS : NO_ANNOTATIONS));

  const [subTab, setSubTab] = useState<ReviewSubTab>("changes");
  const [initGitFailure, setInitGitFailure] = useState<{ error: unknown } | null>(null);
  const [initializingGit, setInitializingGit] = useState(false);
  const [truncateConversation, setTruncateConversation] = useState(false);
  const [confirmRollback, setConfirmRollback] = useState(false);
  const [checkpointLabel, setCheckpointLabel] = useState("");
  const [pendingRollbackId, setPendingRollbackId] = useState<string | null>(null);
  const [localNotice, setLocalNotice] = useState<string | null>(null);

  const shownFailure = initGitFailure ?? (error ? { error } : null);
  const errorView = shownFailure ? describeAppError(shownFailure.error, t) : null;
  const notice = localNotice ?? feedback?.notice ?? null;

  useEffect(() => {
    if (!visible || !conversationId || !workspaceCwd) return;
    setLocalNotice(null);
    void refresh(conversationId);
  }, [visible, conversationId, workspaceCwd, refresh]);

  const seenFeedback = useRef<ReviewFeedback | null>(null);
  useEffect(() => {
    if (visible && feedback) seenFeedback.current = feedback;
  }, [visible, feedback]);
  useEffect(() => {
    if (!conversationId) return;
    return () => {
      if (seenFeedback.current) clearFeedback(seenFeedback.current);
      seenFeedback.current = null;
    };
  }, [conversationId, clearFeedback]);

  const effectiveCheckpointId = useMemo(
    () => resolveEffectiveCheckpointId(scope, checkpoints, selectedCheckpointId),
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

  const handleInitGit = async () => {
    if (!conversationId || !onInitGit) return;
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

  const handleCreateCheckpoint = async () => {
    if (!conversationId || !checkpointLabel.trim() || mutating) return;
    setLocalNotice(null);
    if (await createCheckpoint(conversationId, checkpointLabel)) {
      setCheckpointLabel("");
      setLocalNotice(t("workspace.checkpointCreated"));
      onWorkspaceMutated?.();
    }
  };

  const pendingHookSha = hooks.find((h) => !h.trusted && !h.approved && Boolean(h.configSha256))?.configSha256 ?? null;

  return (
    <div data-testid="review-pane" className="h-full w-full flex flex-col bg-surface">
      <div className="shrink-0 px-3 py-2.5 border-b border-hairline space-y-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          {workspaceCwd && diff?.isGitRepo ? (
            <SegmentedControl<ReviewSubTab>
              size="xs"
              value={subTab}
              onChange={(next) => {
                setSubTab(next);
                setPendingRollbackId(null);
              }}
              options={[
                { value: "changes", label: t("workspace.tabDiff"), icon: <FileDiff className="h-3.5 w-3.5" /> },
                {
                  value: "checkpoints",
                  label: t("workspace.tabCheckpoints", { count: checkpoints.length }),
                  icon: <History className="h-3.5 w-3.5" />,
                },
                {
                  value: "hooks",
                  label: t("workspace.tabHooks", { count: hooks.length }),
                  icon: <Webhook className="h-3.5 w-3.5" />,
                },
              ]}
            />
          ) : (
            <span className="text-xs font-medium text-ink-secondary">{t("review.tabTitle")}</span>
          )}

          <div className="flex items-center gap-1.5">
            {annotations.length > 0 && (
              <Button
                type="button"
                variant="accent"
                size="sm"
                data-testid="review-send-annotations"
                onClick={() => {
                  const formatted = formatReviewAnnotationsMessage(annotations);
                  if (!formatted) return;
                  onSendAnnotations(formatted);
                  if (annotationKey) clearAnnotationsFor(annotationKey);
                }}
              >
                <Send className="h-3.5 w-3.5" />
                <span>{t("review.sendToAgent", { count: annotations.length })}</span>
              </Button>
            )}
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={!conversationId || !workspaceCwd || loading || mutating}
              onClick={() => {
                if (conversationId && workspaceCwd) void refresh(conversationId);
              }}
            >
              <RefreshCw className={cn("h-3.5 w-3.5", loading && "animate-spin")} />
              <span>{t("common.refresh")}</span>
            </Button>
          </div>
        </div>

        {subTab === "changes" && workspaceCwd && diff?.isGitRepo && (
          <>
            <div className="flex flex-wrap items-center justify-between gap-2 text-[12px]">
              <SegmentedControl<ReviewDiffScope>
                size="xs"
                value={scope}
                onChange={(next) => {
                  setScope(next);
                  setConfirmRollback(false);
                  if (conversationId && workspaceCwd) void refresh(conversationId, next);
                }}
                options={[
                  { value: "this_turn", label: t("review.scopeThisTurn") },
                  { value: "conversation", label: t("review.scopeConversation") },
                ]}
              />
              {checkpoints.length > 0 && scope === "this_turn" && (
                <div className="flex items-center gap-1.5 min-w-0 flex-1 max-w-[240px]">
                  <History className="h-3.5 w-3.5 text-ink-muted shrink-0" />
                  <select
                    aria-label={t("review.selectCheckpoint")}
                    value={selectedCheckpointId ?? ""}
                    onChange={(e) => {
                      const normalized = e.target.value || null;
                      setSelectedCheckpointId(normalized);
                      setConfirmRollback(false);
                      if (conversationId && workspaceCwd) void refresh(conversationId, "this_turn", normalized);
                    }}
                    className="min-w-0 flex-1 h-7 rounded-md border border-hairline bg-elevated px-2 text-[11.5px] text-ink-primary focus:border-accent-warm/50 focus:outline-none"
                  >
                    <option value="">{t("review.latestTurnCheckpoint")}</option>
                    {checkpoints.map((cp) => (
                      <option key={cp.id} value={cp.id}>
                        {cp.label} ({cp.snapshotRef.slice(0, 7)})
                      </option>
                    ))}
                  </select>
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
                        onClick={() => {
                          if (!conversationId || !effectiveCheckpointId) return;
                          void rollbackToCheckpoint(conversationId, effectiveCheckpointId, truncateConversation).then((ok) => {
                            if (ok) {
                              setConfirmRollback(false);
                              onWorkspaceMutated?.();
                            }
                          });
                        }}
                      >
                        {t("review.confirmRollback")}
                      </Button>
                      <Button type="button" variant="ghost" size="sm" disabled={mutating} onClick={() => setConfirmRollback(false)}>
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

            <div className="flex flex-wrap items-center gap-1.5">
              <Badge variant="neutral">{t("review.filesChanged", { count: totals.filesCount })}</Badge>
              <Badge variant="emerald" className="font-mono">
                +{totals.additions}
              </Badge>
              <Badge variant="danger" className="font-mono">
                -{totals.deletions}
              </Badge>
            </div>
          </>
        )}
      </div>

      <div className="flex-1 min-h-0 overflow-y-auto p-3 space-y-3">
        {errorView && (
          <div
            data-testid="review-error"
            role="alert"
            className="flex items-center gap-2 rounded-lg border border-accent-rose/35 bg-[var(--accent-rose-soft)] px-3 py-2 text-[12px] text-accent-rose"
          >
            <AlertCircle className="h-4 w-4 shrink-0" />
            <span className="break-words">
              {errorView.summary} {errorView.nextStep}
            </span>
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
            <div className="text-[13px] font-medium text-ink-primary">{t("review.noWorkspaceTitle")}</div>
            <div className="text-[12px] text-ink-muted">{t("review.noWorkspaceBody")}</div>
          </div>
        ) : loading && !diff ? (
          <div role="status" aria-label={t("common.loading")} className="flex items-center justify-center py-12 text-ink-muted">
            <Loader2 className="h-5 w-5 animate-spin" />
          </div>
        ) : errorView && !diff ? null : diff && !diff.isGitRepo ? (
          <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-10 text-center space-y-1.5">
            <FileDiff className="h-6 w-6 mx-auto text-ink-muted" />
            <div className="text-[13px] font-medium text-ink-primary">{t("review.notGitTitle")}</div>
            <div className="text-[12px] text-ink-muted">{t("review.notGitBody")}</div>
            <Button
              type="button"
              variant="outline"
              size="sm"
              data-testid="review-init-git"
              disabled={mutating || initializingGit || !conversationId || !onInitGit}
              onClick={() => void handleInitGit()}
            >
              <GitBranch className="h-3.5 w-3.5" />
              <span>{t("files.initGit")}</span>
            </Button>
          </div>
        ) : subTab === "checkpoints" ? (
          <div className="space-y-3">
            <div className="flex items-center gap-2">
              <input
                type="text"
                data-testid="checkpoint-label-input"
                value={checkpointLabel}
                onChange={(e) => setCheckpointLabel(e.target.value)}
                onKeyDown={(e) => {
                  if (!isImeComposing(e) && e.key === "Enter") {
                    e.preventDefault();
                    void handleCreateCheckpoint();
                  }
                }}
                placeholder={t("workspace.checkpointLabelPlaceholder")}
                className="flex-1 min-w-0 h-8 rounded-lg border border-hairline bg-elevated px-2.5 text-[12.5px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none"
              />
              <Button
                type="button"
                variant="accent"
                size="sm"
                data-testid="checkpoint-create-button"
                disabled={!conversationId || !checkpointLabel.trim() || mutating}
                onClick={() => void handleCreateCheckpoint()}
              >
                <BookmarkPlus className="h-3.5 w-3.5" />
                <span>{t("workspace.checkpointCreate")}</span>
              </Button>
            </div>

            {checkpoints.length === 0 ? (
              <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-8 text-center text-[12.5px] text-ink-muted">
                {t("workspace.checkpointEmpty")}
              </div>
            ) : (
              <div className="space-y-2">
                {checkpoints.map((cp) => {
                  const confirming = pendingRollbackId === cp.id;
                  return (
                    <div
                      key={cp.id}
                      data-testid={`checkpoint-item-${cp.id}`}
                      className="rounded-xl border border-hairline bg-elevated/50 p-3 space-y-2"
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div className="min-w-0 space-y-1">
                          <div className="flex items-center gap-1.5">
                            <GitCommitHorizontal className="h-3.5 w-3.5 text-accent-cool shrink-0" />
                            <span className="text-[13px] font-medium text-ink-primary truncate">{cp.label}</span>
                          </div>
                          <div className="flex flex-wrap items-center gap-2 text-[11px] text-ink-muted">
                            <span className="font-mono">{cp.snapshotRef.slice(0, 10)}</span>
                            <span>{t("workspace.changedFiles", { count: cp.filesChanged })}</span>
                            <span>{cp.createdAt}</span>
                          </div>
                        </div>
                        {!confirming && (
                          <Button
                            type="button"
                            variant="outline"
                            size="xs"
                            data-testid="checkpoint-rollback-trigger"
                            disabled={mutating}
                            onClick={() => setPendingRollbackId(cp.id)}
                          >
                            <RotateCcw className="h-3.5 w-3.5" />
                            <span>{t("workspace.rollbackButton")}</span>
                          </Button>
                        )}
                      </div>
                      {confirming && (
                        <div
                          data-testid="checkpoint-rollback-confirm-box"
                          className="rounded-lg border border-accent-rose/40 bg-[var(--accent-rose-soft)] px-3 py-2 space-y-2"
                        >
                          <div className="flex items-center gap-1.5 text-[12px] font-medium text-accent-rose">
                            <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                            <span>{t("workspace.rollbackConfirmTitle")}</span>
                          </div>
                          <div className="flex items-center justify-end gap-1.5">
                            <Button
                              type="button"
                              variant="ghost"
                              size="xs"
                              data-testid="checkpoint-rollback-cancel"
                              disabled={mutating}
                              onClick={() => setPendingRollbackId(null)}
                            >
                              {t("common.cancel")}
                            </Button>
                            <Button
                              type="button"
                              variant="danger"
                              size="xs"
                              data-testid="checkpoint-rollback-confirm"
                              disabled={mutating}
                              onClick={() => {
                                if (!conversationId) return;
                                void rollbackToCheckpoint(conversationId, cp.id, false).then((ok) => {
                                  if (ok) {
                                    setPendingRollbackId(null);
                                    setLocalNotice(t("workspace.rollbackDone"));
                                    onWorkspaceMutated?.();
                                  }
                                });
                              }}
                            >
                              {mutating ? <Loader2 className="h-3 w-3 animate-spin" /> : <RotateCcw className="h-3 w-3" />}
                              <span>{t("workspace.rollbackConfirmAction")}</span>
                            </Button>
                          </div>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        ) : subTab === "hooks" ? (
          <div data-testid="workspace-hooks-section" className="space-y-3">
            {pendingHookSha && (
              <div
                data-testid="workspace-hooks-approval-banner"
                className="rounded-xl border border-accent-warm/40 bg-[var(--accent-warm-soft)] p-3 space-y-2"
              >
                <div className="flex items-start gap-2 text-[12px] text-ink-primary">
                  <ShieldAlert className="h-4 w-4 text-accent-warm shrink-0 mt-0.5" />
                  <div className="min-w-0 space-y-1">
                    <div className="font-medium">{t("workspace.hooksPendingTitle")}</div>
                    <div className="text-[11px] text-ink-secondary">{t("workspace.hooksPendingDesc")}</div>
                    <div className="font-mono text-[10.5px] text-ink-muted break-all">sha256:{pendingHookSha}</div>
                  </div>
                </div>
                <div className="flex justify-end">
                  <Button
                    type="button"
                    variant="accent"
                    size="xs"
                    data-testid="workspace-hooks-approve-button"
                    disabled={!conversationId || mutating}
                    onClick={() => {
                      if (!conversationId) return;
                      void approveHooks(conversationId, pendingHookSha).then((ok) => {
                        if (ok) setLocalNotice(t("workspace.hooksApprovedNotice"));
                      });
                    }}
                  >
                    {mutating ? <Loader2 className="h-3 w-3 animate-spin" /> : <Check className="h-3 w-3" />}
                    <span>{t("workspace.hooksApproveButton")}</span>
                  </Button>
                </div>
              </div>
            )}

            {hooks.length === 0 ? (
              <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-8 text-center text-[12.5px] text-ink-muted">
                {t("workspace.hooksEmpty")}
              </div>
            ) : (
              <div className="space-y-2">
                {hooks.map((hook, idx) => (
                  <div
                    key={`${hook.source}-${hook.event}-${idx}`}
                    data-testid={`workspace-hook-item-${idx}`}
                    className="rounded-xl border border-hairline bg-elevated/50 p-3 space-y-1.5"
                  >
                    <div className="flex flex-wrap items-center gap-1.5">
                      <Badge variant="cool" className="font-mono">
                        {hook.event}
                      </Badge>
                      <Badge variant={hook.trusted || hook.approved ? "emerald" : "warm"}>
                        {hook.trusted ? (
                          <>
                            <ShieldCheck className="h-3 w-3" />
                            <span>{t("workspace.hooksSourceGlobal")}</span>
                          </>
                        ) : hook.approved ? (
                          <>
                            <ShieldCheck className="h-3 w-3" />
                            <span>{t("workspace.hooksApprovedBadge")}</span>
                          </>
                        ) : (
                          <>
                            <ShieldAlert className="h-3 w-3" />
                            <span>{t("workspace.hooksUnapprovedBadge")}</span>
                          </>
                        )}
                      </Badge>
                      {hook.glob && (
                        <Badge variant="neutral" className="font-mono">
                          {hook.glob}
                        </Badge>
                      )}
                      <span className="ml-auto font-mono text-[11px] text-ink-muted">{hook.timeoutSecs}s</span>
                    </div>
                    <div className="flex items-center gap-1.5 rounded-lg bg-canvas px-2.5 py-1.5 font-mono text-[11.5px] text-ink-primary break-all">
                      <Terminal className="h-3 w-3 text-ink-muted shrink-0" />
                      <span>{hook.command}</span>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        ) : !diff || diff.files.length === 0 ? (
          <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-10 text-center space-y-1.5">
            <FileDiff className="h-6 w-6 mx-auto text-ink-muted" />
            <div className="text-[13px] font-medium text-ink-primary">{t("review.emptyDiffTitle")}</div>
            <div className="text-[12px] text-ink-muted">{t("review.emptyDiffBody")}</div>
          </div>
        ) : (
          diff.files.map((file) => (
            <DiffFileBlock
              key={file.path}
              file={file}
              annotations={annotations}
              canRevert={Boolean(effectiveCheckpointId)}
              mutating={mutating}
              revisions={revisionsByPath[file.path]}
              onAddAnnotation={(ann) => {
                if (annotationKey) addAnnotationFor(annotationKey, ann);
              }}
              onRemoveAnnotation={(id) => {
                if (annotationKey) removeAnnotationFor(annotationKey, id);
              }}
              onRevertFile={(path) => {
                if (!conversationId || !effectiveCheckpointId) return;
                void revertFile(conversationId, effectiveCheckpointId, path).then((ok) => {
                  if (ok) onWorkspaceMutated?.();
                });
              }}
              onQuote={
                onQuote
                  ? (q) => {
                      onQuote(q);
                      setLocalNotice(t("workspace.quoteAdded"));
                    }
                  : undefined
              }
            />
          ))
        )}
      </div>

      {footerSlot !== undefined ? (
        footerSlot
      ) : (
        <CommitFooter
          conversationId={conversationId}
          isGitRepo={Boolean(workspaceCwd && diff?.isGitRepo)}
          files={diff?.files ?? []}
          onCommitted={() => {
            if (conversationId) void refresh(conversationId);
            onWorkspaceMutated?.();
          }}
        />
      )}
    </div>
  );
}

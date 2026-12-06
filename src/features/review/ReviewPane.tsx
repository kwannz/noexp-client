/**
 * 职责：右侧单一改动审查面板，整合 `working_tree`/`this_turn`/`conversation` 三档 Diff 审查、行内批注与 Git blob 引用、分支上下文、文件跳转、可折叠检查点与 Hooks 插槽以及底部提交栏。
 * 边界与依赖：位于 `src/features/review/`，仅依赖 `@/core/*`、`@/ui/*` 与本模块内部组件；Hooks 状态归口 review store，文件打开动作由 `SplitWorkspace` 注入，严格零跨 feature 引用。
 * 核心不变量/约束：Diff 展示统一走 `DiffView`；已保存批注锚定在目标行下方并高亮行号槽；无变更时折叠 `CommitFooter`；所有结果均按 `owner === conversationId` 隔离，不泄露其他对话状态。
 */
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  ChevronDown,
  ChevronRight,
  FileCode2,
  FileDiff,
  GitBranch,
  History,
  Info,
  Loader2,
  MessageSquarePlus,
  Quote,
  RefreshCw,
  RotateCcw,
  Send,
  Trash2,
  Webhook,
} from "lucide-react";
import {
  diffLineNumber,
  fromStructuredDiff,
  parseWorkspaceDiff,
  type UnifiedDiffFile,
} from "@/core/diff";
import { describeAppError } from "@/core/errors";
import { useI18n } from "@/core/i18n";
import { formatQuote } from "@/core/quote";
import { DiffView, type DiffLineContext } from "@/ui/DiffView";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button, InlineNotice, SegmentedControl } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { CheckpointsSection } from "@/features/review/CheckpointsSection";
import { ReviewHooks } from "./ReviewHooks";
import { CommitFooter } from "@/features/review/CommitFooter";
import { reviewAnnotationKey, useReviewStore, type ReviewFeedback } from "@/features/review/store";
import {
  formatReviewAnnotationsMessage,
  MAX_QUOTED_ANNOTATION_LINES,
  resolveEffectiveCheckpointId,
  type ReviewAnnotation,
  type ReviewDiffScope,
} from "@/features/review/types";

const NO_ANNOTATIONS: ReviewAnnotation[] = [];
const NO_HOOKS: ReturnType<typeof useReviewStore.getState>["hooks"] = [];
const NO_CHECKPOINTS: ReturnType<typeof useReviewStore.getState>["checkpoints"] = [];

export interface ReviewPaneProps {
  visible: boolean;
  conversationId: string | null;
  workspaceCwd: string | null;
  workspaceBranch?: string | null;
  worktreePath?: string | null;
  onSendAnnotations: (formattedMessage: string) => void;
  onWorkspaceMutated?: () => void;
  /** The app's single "Initialize Git" action (owned by the workspace store); rejects on failure. */
  onInitGit: (conversationId: string) => Promise<void>;
  /** Adds a quoted changed line (with Git blob revision in working_tree scope) to the task's draft. */
  onQuoteDiffLine?: (quote: string) => void;
  /** Opens a changed file in the Files tab (wired in SplitWorkspace to `useFilesStore.getState().openFile`). */
  onOpenFileInPane?: (relPath: string) => void;
  /** Hooks section injected from SplitWorkspace so `features/review` never imports `features/workspace`. */
  hooksSlot?: ReactNode;
  hooksCount?: number;
  hooksPendingApproval?: boolean;
  footerSlot?: ReactNode;
}

interface PendingLineSelection {
  filePath: string;
  hunkIdx: number;
  startIdx: number;
  endIdx: number;
}

interface FileAnnotationLayout {
  byLineKey: Map<string, ReviewAnnotation[]>;
  highlightedLines: Set<string>;
  unmatched: ReviewAnnotation[];
}

function buildAnnotationLayout(
  file: UnifiedDiffFile,
  annotations: readonly ReviewAnnotation[],
): FileAnnotationLayout {
  const byLineKey = new Map<string, ReviewAnnotation[]>();
  const highlightedLines = new Set<string>();
  const unmatched: ReviewAnnotation[] = [];
  const fileAnnotations = annotations.filter((a) => a.filePath === file.path);
  if (fileAnnotations.length === 0) return { byLineKey, highlightedLines, unmatched };

  for (const ann of fileAnnotations) {
    let exactMatch: string | null = null;
    let rangeMatch: string | null = null;
    file.hunks.forEach((hunk, hunkIdx) => {
      hunk.lines.forEach((line, lineIdx) => {
        const ln = diffLineNumber(line);
        const key = `${hunkIdx}:${lineIdx}`;
        if (ln >= ann.startLine && ln <= ann.endLine) {
          highlightedLines.add(key);
          rangeMatch = key;
          if (ln === ann.endLine) exactMatch = key;
        }
      });
    });
    const anchorKey = exactMatch ?? rangeMatch;
    if (anchorKey) {
      const list = byLineKey.get(anchorKey) ?? [];
      list.push(ann);
      byLineKey.set(anchorKey, list);
    } else {
      unmatched.push(ann);
    }
  }
  return { byLineKey, highlightedLines, unmatched };
}

export function ReviewPane({
  visible,
  conversationId,
  workspaceCwd,
  workspaceBranch = null,
  worktreePath = null,
  onSendAnnotations,
  onWorkspaceMutated,
  onInitGit,
  onQuoteDiffLine,
  onOpenFileInPane,
  hooksSlot: injectedHooks,
  hooksCount: injectedHooksCount,
  hooksPendingApproval: injectedHooksPending,
  footerSlot,
}: ReviewPaneProps) {
  const { t } = useI18n();
  const scope = useReviewStore((s) => s.scope);
  const selectedCheckpointId = useReviewStore((s) => s.selectedCheckpointId);
  // Results belong to the task that read them; an unbound or different task sees none of them.
  const ownsResults = useReviewStore((s) => Boolean(workspaceCwd) && s.owner !== null && s.owner === conversationId);
  const storedDiff = useReviewStore((s) => s.diff);
  const storedWorkingTreeDiffText = useReviewStore((s) => s.workingTreeDiffText);
  const storedBranch = useReviewStore((s) => s.branch);
  const storedWorktreePath = useReviewStore((s) => s.worktreePath);
  const storedHooks = useReviewStore((s) => s.hooks);
  const storedCheckpoints = useReviewStore((s) => s.checkpoints);
  const storedError = useReviewStore((s) => s.error);
  // A revert or rollback result belongs to the task it changed, even if it finished while another was shown.
  const feedback = useReviewStore((s) => (workspaceCwd && conversationId ? s.feedback[conversationId] ?? null : null));
  const diff = ownsResults ? storedDiff : null;
  const workingTreeDiffText = ownsResults ? storedWorkingTreeDiffText : "";
  const hooks = ownsResults ? storedHooks : NO_HOOKS;
  const hooksCount = injectedHooksCount ?? hooks.length;
  const hooksPendingApproval = injectedHooksPending ?? hooks.some((h) => !h.trusted && !h.approved && Boolean(h.configSha256));
  const checkpoints = ownsResults ? storedCheckpoints : NO_CHECKPOINTS;
  const error = (ownsResults ? storedError : null) ?? feedback?.error ?? null;
  const notice = feedback?.notice ?? null;
  const annotationKey =
    conversationId && workspaceCwd ? reviewAnnotationKey(conversationId, workspaceCwd) : null;
  const annotations = useReviewStore((s) =>
    annotationKey ? (s.annotationsByKey[annotationKey] ?? NO_ANNOTATIONS) : NO_ANNOTATIONS,
  );
  const loading = useReviewStore((s) => s.loading);
  const mutating = useReviewStore((s) => s.mutating);
  const setScope = useReviewStore((s) => s.setScope);
  const setSelectedCheckpointId = useReviewStore((s) => s.setSelectedCheckpointId);
  const refresh = useReviewStore((s) => s.refresh);
  const clearFeedback = useReviewStore((s) => s.clearFeedback);
  const addAnnotationFor = useReviewStore((s) => s.addAnnotation);
  const removeAnnotationFor = useReviewStore((s) => s.removeAnnotation);
  const clearAnnotationsFor = useReviewStore((s) => s.clearAnnotations);
  const createCheckpoint = useReviewStore((s) => s.createCheckpoint);
  const reviewHunk = useReviewStore((s) => s.reviewHunk);
  const revertFile = useReviewStore((s) => s.revertFile);
  const rollbackToCheckpoint = useReviewStore((s) => s.rollbackToCheckpoint);

  const [initGitFailure, setInitGitFailure] = useState<{ error: unknown } | null>(null);
  const [initializingGit, setInitializingGit] = useState(false);
  const [localNotice, setLocalNotice] = useState<string | null>(null);
  const [truncateConversation, setTruncateConversation] = useState(false);
  const [confirmRollback, setConfirmRollback] = useState(false);
  const [confirmRevertPath, setConfirmRevertPath] = useState<string | null>(null);
  const [selection, setSelection] = useState<PendingLineSelection | null>(null);
  const [commentDraft, setCommentDraft] = useState("");
  const [hooksExpanded, setHooksExpanded] = useState(false);

  const hooksSlot = injectedHooks ?? <ReviewHooks conversationId={conversationId} hooks={hooks}
    onApproved={() => { setLocalNotice(t("workspace.hooksApprovedNotice")); onWorkspaceMutated?.(); }} />;
  const shownFailure = initGitFailure ?? (error ? { error } : null);
  const errorView = shownFailure ? describeAppError(shownFailure.error, t) : null;
  const shownNotice = localNotice ?? notice;
  const activeBranch = (ownsResults ? storedBranch : null) ?? workspaceBranch;
  const activeWorktree = (ownsResults ? storedWorktreePath : null) ?? worktreePath;

  useEffect(() => {
    setSelection(null);
    setCommentDraft("");
    setConfirmRevertPath(null);
    setConfirmRollback(false);
    setLocalNotice(null);
    if (!visible || !conversationId || !workspaceCwd) return;
    void refresh(conversationId);
  }, [visible, conversationId, workspaceCwd, refresh]);

  // A result is reported once in its own task: leaving that task drops it only if Review showed it,
  // so a result that landed while Review was hidden waits for the user to see it.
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

  const parsedWorkingTree = useMemo(
    () => parseWorkspaceDiff(workingTreeDiffText),
    [workingTreeDiffText],
  );

  const files: UnifiedDiffFile[] = useMemo(() => {
    if (!diff || !diff.isGitRepo) return [];
    if (scope === "working_tree") return parsedWorkingTree.files;
    return fromStructuredDiff(diff);
  }, [diff, scope, parsedWorkingTree.files]);

  const effectiveCheckpointId = useMemo(
    () => resolveEffectiveCheckpointId(scope, checkpoints, selectedCheckpointId),
    [scope, checkpoints, selectedCheckpointId],
  );

  const totals = useMemo(() => {
    if (scope === "working_tree") {
      return {
        filesCount: parsedWorkingTree.stats.filesChanged,
        additions: parsedWorkingTree.stats.additions,
        deletions: parsedWorkingTree.stats.deletions,
      };
    }
    let additions = 0;
    let deletions = 0;
    for (const f of files) {
      additions += f.additions;
      deletions += f.deletions;
    }
    return { filesCount: files.length, additions, deletions };
  }, [scope, parsedWorkingTree.stats, files]);

  const annotationLayouts = useMemo(() => {
    const map = new Map<string, FileAnnotationLayout>();
    for (const file of files) {
      map.set(file.path, buildAnnotationLayout(file, annotations));
    }
    return map;
  }, [files, annotations]);

  const handleScopeChange = (next: ReviewDiffScope) => {
    setScope(next);
    setSelection(null);
    setCommentDraft("");
    setConfirmRollback(false);
    setConfirmRevertPath(null);
    setLocalNotice(null);
    if (conversationId && workspaceCwd) {
      void refresh(conversationId, next);
    }
  };

  const handleCheckpointSelect = (cpId: string) => {
    const normalized = cpId || null;
    setSelectedCheckpointId(normalized);
    setConfirmRollback(false);
    setSelection(null);
    if (conversationId && workspaceCwd && scope === "this_turn") {
      void refresh(conversationId, "this_turn", normalized);
    }
  };

  const handleLineSelect = ({ file, hunkIdx, lineIdx, shiftKey }: DiffLineContext & { shiftKey: boolean }) => {
    setLocalNotice(null);
    if (shiftKey && selection && selection.filePath === file.path && selection.hunkIdx === hunkIdx) {
      setSelection({
        filePath: file.path,
        hunkIdx,
        startIdx: Math.min(selection.startIdx, lineIdx),
        endIdx: Math.max(selection.startIdx, lineIdx),
      });
      return;
    }
    if (
      selection &&
      selection.filePath === file.path &&
      selection.hunkIdx === hunkIdx &&
      selection.startIdx === lineIdx &&
      selection.endIdx === lineIdx
    ) {
      setSelection(null);
      setCommentDraft("");
      return;
    }
    setSelection({ filePath: file.path, hunkIdx, startIdx: lineIdx, endIdx: lineIdx });
  };

  const handleSaveAnnotation = (file: UnifiedDiffFile) => {
    if (!selection || !annotationKey || !commentDraft.trim() || selection.filePath !== file.path) return;
    const hunk = file.hunks[selection.hunkIdx];
    if (!hunk) return;
    const slice = hunk.lines.slice(selection.startIdx, selection.endIdx + 1);
    if (slice.length === 0) return;
    const startLine = diffLineNumber(slice[0]);
    const endLine = diffLineNumber(slice[slice.length - 1]);
    addAnnotationFor(annotationKey, {
      filePath: file.path,
      startLine: Math.min(startLine, endLine),
      endLine: Math.max(startLine, endLine),
      quotedLines: slice.slice(0, MAX_QUOTED_ANNOTATION_LINES).map((l) => l.text),
      comment: commentDraft.trim(),
    });
    setCommentDraft("");
    setSelection(null);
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
    setLocalNotice(null);
    const ok = await revertFile(conversationId, effectiveCheckpointId, filePath);
    if (ok) {
      setConfirmRevertPath(null);
      onWorkspaceMutated?.();
    }
  };

  const handleConfirmRollback = async () => {
    if (!conversationId || !effectiveCheckpointId) return;
    setLocalNotice(null);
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

  const handleCreateManualCheckpoint = async (label: string) => {
    if (!conversationId) return false;
    setLocalNotice(null);
    const created = await createCheckpoint(conversationId, label);
    if (created) {
      setLocalNotice(t("workspace.checkpointCreated"));
      onWorkspaceMutated?.();
      return true;
    }
    return false;
  };

  const handleRollbackFromList = async (checkpointId: string, truncate: boolean) => {
    if (!conversationId) return false;
    setLocalNotice(null);
    const ok = await rollbackToCheckpoint(conversationId, checkpointId, truncate);
    if (ok) {
      setLocalNotice(t("workspace.rollbackDone"));
      onWorkspaceMutated?.();
    }
    return ok;
  };

  const renderAnnotationCard = (ann: ReviewAnnotation) => (
    <div
      key={ann.id}
      data-testid={`review-annotation-${ann.id}`}
      className="flex items-start justify-between gap-2 rounded-lg border border-hairline bg-elevated/70 px-2.5 py-1.5 text-[12px] font-sans"
    >
      <div className="min-w-0 space-y-0.5">
        <div className="font-mono text-[11px] text-accent-cool">
          {ann.filePath}:
          {ann.startLine === ann.endLine
            ? ann.startLine
            : `${ann.startLine}-${ann.endLine}`}
        </div>
        <div className="text-ink-primary break-words">{ann.comment}</div>
      </div>
      <Button
        type="button"
        variant="ghost"
        size="icon"
        aria-label={t("review.removeAnnotation")}
        onClick={() => {
          if (annotationKey) removeAnnotationFor(annotationKey, ann.id);
        }}
      >
        <Trash2 className="h-3.5 w-3.5" />
      </Button>
    </div>
  );

  const renderLineAccessory = ({ file, hunkIdx, lineIdx, line }: DiffLineContext) => {
    const layout = annotationLayouts.get(file.path);
    const anchored = layout?.byLineKey.get(`${hunkIdx}:${lineIdx}`) ?? NO_ANNOTATIONS;
    const isEditorAnchor =
      selection !== null &&
      selection.filePath === file.path &&
      selection.hunkIdx === hunkIdx &&
      selection.endIdx === lineIdx;

    if (anchored.length === 0 && !isEditorAnchor) return null;

    const hunk = file.hunks[hunkIdx];
    const anchor = scope === "working_tree" && selection && selection.startIdx === selection.endIdx ? line.anchor : undefined;
    const quoteLocation =
      anchor &&
      t(line.kind === "add" ? "workspace.addedLine" : "workspace.removedLine", {
        path: /[\u0000-\u001f\u007f]/.test(anchor.path) ? JSON.stringify(anchor.path) : anchor.path,
        line: anchor.line,
      });
    const quoteSource =
      quoteLocation && (anchor.revision ? `${quoteLocation} · Git ${anchor.revision}` : quoteLocation);
    const linePrefix = line.kind === "add" ? "+" : line.kind === "del" ? "-" : " ";

    return (
      <div className="font-sans">
        {anchored.length > 0 && (
          <div className="px-3 py-1.5 bg-surface/80 border-y border-hairline/70 space-y-1.5">
            {anchored.map(renderAnnotationCard)}
          </div>
        )}

        {isEditorAnchor && selection && hunk && (
          <div className="px-3 py-2 bg-surface border-y border-accent-warm/40 space-y-2">
            {quoteSource && anchor && onQuoteDiffLine && !mutating && (
              <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-hairline bg-elevated/70 px-2.5 py-1.5">
                <span className="min-w-0 flex-1 break-words text-[11px] text-ink-secondary" title={quoteSource}>
                  {quoteLocation}
                  {anchor.revision ? ` · Git ${anchor.revision.slice(0, 12)}` : ""}
                </span>
                <Button
                  type="button"
                  size="xs"
                  variant="outline"
                  data-testid="review-quote-line"
                  onClick={() => {
                    onQuoteDiffLine(formatQuote(quoteSource, `${linePrefix}${line.text}`));
                    setSelection(null);
                    setCommentDraft("");
                    setLocalNotice(t("workspace.quoteAdded"));
                  }}
                >
                  <Quote className="h-3 w-3" />
                  <span>{t("workspace.quoteLine")}</span>
                </Button>
              </div>
            )}

            <div className="flex items-center justify-between text-[11px] text-ink-muted">
              <span className="flex items-center gap-1">
                <MessageSquarePlus className="h-3.5 w-3.5 text-accent-warm" />
                {t("review.annotateSelection", {
                  path: file.path,
                  lines:
                    selection.startIdx === selection.endIdx
                      ? String(diffLineNumber(hunk.lines[selection.startIdx]))
                      : `${diffLineNumber(hunk.lines[selection.startIdx])}-${diffLineNumber(hunk.lines[selection.endIdx])}`,
                })}
              </span>
              <span>{t("review.shiftClickRangeHint")}</span>
            </div>
            <textarea
              rows={2}
              data-testid="review-annotation-input"
              value={commentDraft}
              onChange={(e) => setCommentDraft(e.target.value)}
              onKeyDown={(e) => {
                if (isImeComposing(e)) return;
                if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
                  e.preventDefault();
                  handleSaveAnnotation(file);
                }
              }}
              placeholder={t("review.annotationPlaceholder")}
              className="w-full rounded-lg border border-hairline bg-elevated px-2.5 py-1.5 text-[12px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/60 focus:outline-none"
            />
            <div className="flex items-center justify-end gap-1.5">
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={() => {
                  setSelection(null);
                  setCommentDraft("");
                }}
              >
                {t("common.cancel")}
              </Button>
              <Button
                type="button"
                variant="accent"
                size="sm"
                data-testid="review-annotation-save"
                disabled={!commentDraft.trim()}
                onClick={() => handleSaveAnnotation(file)}
              >
                {t("review.addAnnotation")}
              </Button>
            </div>
          </div>
        )}
      </div>
    );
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
              { value: "working_tree", label: t("review.scopeWorkingTree") },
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
                <span>{t("review.sendToAgent", { count: annotations.length })}</span>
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
              <RefreshCw className={cn("h-3.5 w-3.5", loading && "animate-spin")} />
              <span>{t("common.refresh")}</span>
            </Button>
          </div>
        </div>

        {/* Branch / worktree context + diff summary */}
        {workspaceCwd && diff?.isGitRepo && (
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-1.5 min-w-0">
              {activeBranch && (
                <Badge variant="neutral" className="font-mono max-w-[200px]" title={activeWorktree ?? activeBranch}>
                  <GitBranch className="h-3 w-3 shrink-0 text-ink-muted" />
                  <span className="truncate">{activeBranch}</span>
                </Badge>
              )}
              {activeWorktree && (
                <Badge variant="cool" title={activeWorktree}>
                  {t("workspace.worktreeButton")}
                </Badge>
              )}
            </div>
            <div className="flex flex-wrap items-center gap-1.5">
              <Badge variant="neutral">
                {t("review.filesChanged", { count: totals.filesCount })}
              </Badge>
              <Badge variant="emerald" className="font-mono tabular-nums">
                +{totals.additions}
              </Badge>
              <Badge variant="danger" className="font-mono tabular-nums">
                -{totals.deletions}
              </Badge>
            </div>
          </div>
        )}

        {/* Turn checkpoint selector & quick rollback (this_turn / conversation scopes) */}
        {workspaceCwd && diff?.isGitRepo && scope !== "working_tree" && checkpoints.length > 0 && (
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
      </div>

      {/* Main Scrollable Changes-First Area */}
      <div className="flex-1 min-h-0 overflow-y-auto p-3 space-y-3">
        {errorView && (
          <div data-testid="review-error">
            <InlineNotice tone="error">
              {errorView.summary} {errorView.nextStep}
            </InlineNotice>
          </div>
        )}

        {shownNotice && (
          <div data-testid="review-notice">
            <InlineNotice tone="success">{shownNotice}</InlineNotice>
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
          <div role="status" aria-label={t("common.loading")} className="flex items-center justify-center py-12 text-ink-muted">
            <Loader2 className="h-5 w-5 animate-spin" />
          </div>
        ) : !diff ? null : !diff.isGitRepo ? (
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
        ) : files.length === 0 ? (
          <div className="rounded-xl border border-hairline bg-elevated/40 px-4 py-8 text-center space-y-1.5">
            <FileDiff className="h-6 w-6 mx-auto text-ink-muted" />
            <div className="text-[13px] font-medium text-ink-primary">
              {t("review.emptyDiffTitle")}
            </div>
            <div className="text-[12px] text-ink-muted">
              {t("review.emptyDiffBody")}
            </div>
          </div>
        ) : (
          <DiffView
                renderHunkActions={(file, hunk, hunkIdx) => conversationId && (
                  <div className="flex gap-1 font-sans">
                    <Button size="xs" variant="ghost" disabled={mutating} data-testid={`review-accept-hunk-${hunkIdx}`} title={t("review.acceptHunkHint")}
                      onClick={() => void reviewHunk(conversationId, file.path, hunk, "accept").then((ok) => {
                        if (ok) { setLocalNotice(t("review.hunkAccepted")); onWorkspaceMutated?.(); }
                      })}>{t("review.acceptHunk")}</Button>
                    <Button size="xs" variant="ghost" disabled={mutating} data-testid={`review-reject-hunk-${hunkIdx}`}
                      onClick={() => void reviewHunk(conversationId, file.path, hunk, "reject").then((ok) => {
                        if (ok) { setLocalNotice(t("review.hunkRejected")); onWorkspaceMutated?.(); }
                      })}>{t("review.rejectHunk")}</Button>
                  </div>
                )}
            files={files}
            testId="review-diff-view"
            fileTestIdPrefix="review-file-"
            lineActionTitle={
              scope === "working_tree" && onQuoteDiffLine
                ? t("review.clickLineToQuoteOrAnnotate")
                : t("review.clickLineToAnnotate")
            }
            isLineSelectable={() => !mutating}
            isLineSelected={({ file, hunkIdx, lineIdx }) =>
              selection !== null &&
              selection.filePath === file.path &&
              selection.hunkIdx === hunkIdx &&
              lineIdx >= selection.startIdx &&
              lineIdx <= selection.endIdx
            }
            isLineHighlighted={({ file, hunkIdx, lineIdx }) =>
              annotationLayouts.get(file.path)?.highlightedLines.has(`${hunkIdx}:${lineIdx}`) ?? false
            }
            onLineSelect={handleLineSelect}
            renderLineAccessory={renderLineAccessory}
            renderFileActions={(file) => {
              const canRevert = Boolean(effectiveCheckpointId);
              const isConfirmingRevert = confirmRevertPath === file.path;
              return (
                <>
                  {onOpenFileInPane && file.status !== "deleted" && (
                    <Button
                      type="button"
                      variant="ghost"
                      size="xs"
                      data-testid={`review-open-file-${file.path}`}
                      title={t("review.openInFiles")}
                      aria-label={t("review.openInFiles")}
                      onClick={() => onOpenFileInPane(file.path)}
                    >
                      <FileCode2 className="h-3.5 w-3.5" />
                    </Button>
                  )}
                  {canRevert &&
                    (isConfirmingRevert ? (
                      <>
                        <Button
                          type="button"
                          variant="danger"
                          size="xs"
                          disabled={mutating}
                          onClick={() => void handleRevertFile(file.path)}
                        >
                          {t("review.confirmRevert")}
                        </Button>
                        <Button
                          type="button"
                          variant="ghost"
                          size="xs"
                          disabled={mutating}
                          onClick={() => setConfirmRevertPath(null)}
                        >
                          {t("common.cancel")}
                        </Button>
                      </>
                    ) : (
                      <Button
                        type="button"
                        variant="ghost"
                        size="xs"
                        data-testid={`review-revert-${file.path}`}
                        disabled={mutating}
                        onClick={() => setConfirmRevertPath(file.path)}
                      >
                        <RotateCcw className="h-3 w-3" />
                        <span>{t("review.revertFile")}</span>
                      </Button>
                    ))}
                </>
              );
            }}
            renderFileFooter={(file) => {
              const unmatched = annotationLayouts.get(file.path)?.unmatched ?? NO_ANNOTATIONS;
              if (unmatched.length === 0) return null;
              return (
                <div className="border-t border-hairline bg-surface/70 px-3 py-2 space-y-1.5 font-sans">
                  {unmatched.map(renderAnnotationCard)}
                </div>
              );
            }}
          />
        )}

        {/* Collapsible Checkpoints section (no nested sub-tabs) */}
        {workspaceCwd && diff?.isGitRepo && (
          <CheckpointsSection
            conversationId={conversationId}
            checkpoints={checkpoints}
            mutating={mutating}
            onCreateCheckpoint={handleCreateManualCheckpoint}
            onRollbackCheckpoint={handleRollbackFromList}
          />
        )}

        {/* Collapsible Hooks section, owned by the review store. */}
        {workspaceCwd && diff?.isGitRepo && hooksSlot && (
          <section
            data-testid="review-hooks-section"
            className="rounded-xl border border-hairline bg-elevated/30 overflow-hidden"
          >
            <button
              type="button"
              data-testid="review-hooks-toggle"
              aria-expanded={hooksExpanded}
              onClick={() => setHooksExpanded((prev) => !prev)}
              className="w-full flex items-center justify-between gap-2 px-3 py-2 text-left text-[12px] font-medium text-ink-primary hover:bg-subtle transition-colors"
            >
              <span className="flex items-center gap-1.5 min-w-0">
                {hooksExpanded ? (
                  <ChevronDown className="h-3.5 w-3.5 text-ink-muted shrink-0" />
                ) : (
                  <ChevronRight className="h-3.5 w-3.5 text-ink-muted shrink-0" />
                )}
                <Webhook className="h-3.5 w-3.5 text-ink-muted shrink-0" />
                <span className="truncate">
                  {t("workspace.tabHooks", { count: hooksCount })}
                </span>
              </span>
              {hooksPendingApproval && (
                <Badge variant="warm">{t("workspace.hooksUnapprovedBadge")}</Badge>
              )}
            </button>

            {hooksExpanded && (
              <div className="border-t border-hairline px-3 py-2.5">
                {hooksSlot}
              </div>
            )}
          </section>
        )}
      </div>

      {/* Commit & Push Footer (collapsed to compact status line when files.length === 0) */}
      {footerSlot ?? (
        <CommitFooter
          conversationId={conversationId}
          isGitRepo={Boolean(workspaceCwd && diff?.isGitRepo)}
          files={files}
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

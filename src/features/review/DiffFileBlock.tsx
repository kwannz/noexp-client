/**
 * 职责：单文件结构化 Diff 块视图（支持折叠、Shift 区间选行、行内审阅批注、单文件还原与草稿行引用 `onQuote`）。
 * 边界与依赖：仅依赖 `@/core/{bindings,i18n,quote}`、`@/ui/{ime,primitives,utils}` 与 `./types`，零跨 `features/` 依赖。
 * 核心不变量/约束：批注快捷键 `Cmd/Ctrl+Enter` 受 `isImeComposing` 守卫；引用变更行时自动附带 Git 对象 SHA 锚点（若有）。
 */
import { useState } from "react";
import { ChevronDown, ChevronRight, MessageSquarePlus, Quote, RotateCcw, Trash2 } from "lucide-react";
import type { DiffFile, DiffLine } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { formatQuote } from "@/core/quote";
import { isImeComposing } from "@/ui/ime";
import { Badge, Button } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { MAX_QUOTED_ANNOTATION_LINES, type ReviewAnnotation } from "@/features/review/types";

interface DiffFileBlockProps {
  file: DiffFile;
  annotations: ReviewAnnotation[];
  canRevert: boolean;
  mutating: boolean;
  revisions?: { before: string | null; after: string | null };
  onAddAnnotation: (annotation: Omit<ReviewAnnotation, "id">) => void;
  onRemoveAnnotation: (id: string) => void;
  onRevertFile: (filePath: string) => void;
  onQuote?: (quote: string) => void;
}

interface PendingSelection {
  hunkIdx: number;
  startIdx: number;
  endIdx: number;
}

function lineNumberFor(line: DiffLine): number {
  return line.newLine ?? line.oldLine ?? 1;
}

export function DiffFileBlock({
  file,
  annotations,
  canRevert,
  mutating,
  revisions,
  onAddAnnotation,
  onRemoveAnnotation,
  onRevertFile,
  onQuote,
}: DiffFileBlockProps) {
  const { t } = useI18n();
  const [collapsed, setCollapsed] = useState(false);
  const [selection, setSelection] = useState<PendingSelection | null>(null);
  const [commentDraft, setCommentDraft] = useState("");
  const [confirmRevert, setConfirmRevert] = useState(false);

  const fileAnnotations = annotations.filter((a) => a.filePath === file.path);

  const handleLineClick = (hunkIdx: number, lineIdx: number, shiftKey: boolean) => {
    if (shiftKey && selection && selection.hunkIdx === hunkIdx) {
      setSelection({ hunkIdx, startIdx: Math.min(selection.startIdx, lineIdx), endIdx: Math.max(selection.startIdx, lineIdx) });
      return;
    }
    setSelection({ hunkIdx, startIdx: lineIdx, endIdx: lineIdx });
  };

  const handleSaveAnnotation = () => {
    if (!selection || !commentDraft.trim()) return;
    const hunk = file.hunks[selection.hunkIdx];
    if (!hunk) return;
    const slice = hunk.lines.slice(selection.startIdx, selection.endIdx + 1);
    if (slice.length === 0) return;
    const startLine = lineNumberFor(slice[0]);
    const endLine = lineNumberFor(slice[slice.length - 1]);
    onAddAnnotation({
      filePath: file.path,
      startLine: Math.min(startLine, endLine),
      endLine: Math.max(startLine, endLine),
      quotedLines: slice.slice(0, MAX_QUOTED_ANNOTATION_LINES).map((l) => l.text),
      comment: commentDraft.trim(),
    });
    setCommentDraft("");
    setSelection(null);
  };

  const handleQuoteSelection = () => {
    if (!selection || !onQuote) return;
    const hunk = file.hunks[selection.hunkIdx];
    const first = hunk?.lines[selection.startIdx];
    if (!hunk || !first) return;
    const slice = hunk.lines.slice(selection.startIdx, selection.endIdx + 1);
    const safePath = /[\u0000-\u001f\u007f]/.test(file.path) ? JSON.stringify(file.path) : file.path;
    const loc = t(first.kind === "del" ? "workspace.removedLine" : "workspace.addedLine", {
      path: safePath,
      line: lineNumberFor(first),
    });
    const rev = first.kind === "del" ? revisions?.before : revisions?.after;
    const source = rev ? `${loc} · Git ${rev}` : loc;
    onQuote(formatQuote(source, slice.map((l) => l.text).join("\n")));
    setSelection(null);
    setCommentDraft("");
  };

  const statusTone = file.status === "added" ? "emerald" : file.status === "deleted" ? "danger" : "neutral";

  return (
    <div data-testid={`review-file-${file.path}`} className="rounded-xl border border-hairline bg-elevated/40 overflow-hidden">
      <div className="flex items-center justify-between gap-2 px-3 py-2 bg-subtle/60 border-b border-hairline">
        <button
          type="button"
          onClick={() => setCollapsed((c) => !c)}
          className="flex items-center gap-1.5 min-w-0 text-left flex-1"
        >
          {collapsed ? (
            <ChevronRight className="h-3.5 w-3.5 text-ink-muted shrink-0" />
          ) : (
            <ChevronDown className="h-3.5 w-3.5 text-ink-muted shrink-0" />
          )}
          <span className="font-mono text-[12px] font-medium text-ink-primary truncate">{file.path}</span>
          <Badge variant={statusTone} className="text-[10px] shrink-0">
            {file.status}
          </Badge>
          {file.additions > 0 && <span className="font-mono text-[11px] text-accent-emerald shrink-0">+{file.additions}</span>}
          {file.deletions > 0 && <span className="font-mono text-[11px] text-accent-rose shrink-0">-{file.deletions}</span>}
        </button>

        {canRevert && (
          <div className="flex items-center gap-1 shrink-0">
            {confirmRevert ? (
              <>
                <Button
                  type="button"
                  variant="danger"
                  size="sm"
                  disabled={mutating}
                  onClick={() => {
                    setConfirmRevert(false);
                    onRevertFile(file.path);
                  }}
                >
                  {t("review.confirmRevert")}
                </Button>
                <Button type="button" variant="ghost" size="sm" disabled={mutating} onClick={() => setConfirmRevert(false)}>
                  {t("common.cancel")}
                </Button>
              </>
            ) : (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                data-testid={`review-revert-${file.path}`}
                disabled={mutating}
                onClick={() => setConfirmRevert(true)}
              >
                <RotateCcw className="h-3 w-3" />
                <span>{t("review.revertFile")}</span>
              </Button>
            )}
          </div>
        )}
      </div>

      {!collapsed && (
        <div className="overflow-x-auto font-mono text-[11.5px] leading-relaxed">
          {file.hunks.length === 0 ? (
            <div className="px-3 py-2.5 text-[12px] font-sans text-ink-muted">{t("review.binaryOrModeOnly")}</div>
          ) : (
            file.hunks.map((hunk, hunkIdx) => (
              <div key={`${hunkIdx}-${hunk.header}`}>
                <div className="px-3 py-1 bg-[var(--accent-cool-soft)]/40 text-accent-cool border-y border-hairline/60 text-[11px]">
                  {hunk.header}
                </div>
                {hunk.lines.map((line, lineIdx) => {
                  const isSelected =
                    selection !== null &&
                    selection.hunkIdx === hunkIdx &&
                    lineIdx >= selection.startIdx &&
                    lineIdx <= selection.endIdx;
                  const isAdd = line.kind === "add";
                  const isDel = line.kind === "del";
                  const isEditorAnchor = selection !== null && selection.hunkIdx === hunkIdx && selection.endIdx === lineIdx;

                  return (
                    <div key={`${hunkIdx}-${lineIdx}`}>
                      <button
                        type="button"
                        onClick={(e) => handleLineClick(hunkIdx, lineIdx, e.shiftKey)}
                        title={t("review.clickLineToAnnotate")}
                        className={cn(
                          "w-full flex items-stretch text-left px-2 py-0.5 transition-colors hover:bg-subtle/70",
                          isAdd && "bg-[var(--accent-emerald-soft)]/55 text-accent-emerald",
                          isDel && "bg-[var(--accent-rose-soft)]/55 text-accent-rose",
                          !isAdd && !isDel && "text-ink-secondary",
                          isSelected && "ring-1 ring-inset ring-accent-warm/70 bg-accent-warm/10",
                        )}
                      >
                        <span className="w-9 shrink-0 pr-2 text-right select-none text-ink-muted/70 text-[10.5px]">
                          {line.oldLine ?? ""}
                        </span>
                        <span className="w-9 shrink-0 pr-2 text-right select-none text-ink-muted/70 text-[10.5px]">
                          {line.newLine ?? ""}
                        </span>
                        <span className="w-4 shrink-0 select-none text-center opacity-75">{isAdd ? "+" : isDel ? "-" : " "}</span>
                        <span className="whitespace-pre flex-1 min-w-0">{line.text || " "}</span>
                      </button>

                      {isEditorAnchor && (
                        <div className="px-3 py-2 bg-surface border-y border-accent-warm/40 font-sans space-y-2">
                          <div className="flex items-center justify-between text-[11px] text-ink-muted">
                            <span className="flex items-center gap-1">
                              <MessageSquarePlus className="h-3.5 w-3.5 text-accent-warm" />
                              {t("review.annotateSelection", {
                                path: file.path,
                                lines:
                                  selection.startIdx === selection.endIdx
                                    ? String(lineNumberFor(hunk.lines[selection.startIdx]))
                                    : `${lineNumberFor(hunk.lines[selection.startIdx])}-${lineNumberFor(hunk.lines[selection.endIdx])}`,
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
                              if (!isImeComposing(e) && (e.metaKey || e.ctrlKey) && e.key === "Enter") {
                                e.preventDefault();
                                handleSaveAnnotation();
                              }
                            }}
                            placeholder={t("review.annotationPlaceholder")}
                            className="w-full rounded-lg border border-hairline bg-elevated px-2.5 py-1.5 text-[12px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/60 focus:outline-none"
                          />
                          <div className="flex items-center justify-end gap-1.5">
                            {onQuote && (
                              <Button type="button" variant="outline" size="sm" onClick={handleQuoteSelection}>
                                <Quote className="h-3.5 w-3.5" />
                                {t("workspace.quoteLine")}
                              </Button>
                            )}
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
                              onClick={handleSaveAnnotation}
                            >
                              {t("review.addAnnotation")}
                            </Button>
                          </div>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            ))
          )}

          {fileAnnotations.length > 0 && (
            <div className="border-t border-hairline bg-surface/70 px-3 py-2 space-y-1.5 font-sans">
              {fileAnnotations.map((ann) => (
                <div
                  key={ann.id}
                  data-testid={`review-annotation-${ann.id}`}
                  className="flex items-start justify-between gap-2 rounded-lg border border-hairline bg-elevated/70 px-2.5 py-1.5 text-[12px]"
                >
                  <div className="min-w-0 space-y-0.5">
                    <div className="font-mono text-[11px] text-accent-cool">
                      {ann.filePath}:{ann.startLine === ann.endLine ? ann.startLine : `${ann.startLine}-${ann.endLine}`}
                    </div>
                    <div className="text-ink-primary break-words">{ann.comment}</div>
                  </div>
                  <Button type="button" variant="ghost" size="icon" aria-label={t("review.removeAnnotation")} onClick={() => onRemoveAnnotation(ann.id)}>
                    <Trash2 className="h-3.5 w-3.5" />
                  </Button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

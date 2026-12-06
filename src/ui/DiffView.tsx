/**
 * 职责：共享统一 Diff 视图组件，消费单一归一化 `UnifiedDiffFile[]` 模型，提供吸顶文件头、三语状态徽章、自由拖选复制代码流与行号槽点击回调。
 * 边界与依赖：位于 `src/ui/`，仅依赖 `@/core/diff`、`@/core/i18n`、`@/ui/primitives` 与 `@/ui/utils`；不包含任何 feature 状态或 IPC 调用。
 * 核心不变量/约束：代码正文严禁包裹在 `<button>` 内以保证原生拖选复制；文件卡片容器不使用 `overflow-hidden` 以确保 `sticky top-0` 文件头在滚动容器中生效。
 */
import { useState, type ReactNode } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import type { DiffFileStatus, UnifiedDiffFile, UnifiedDiffHunk, UnifiedDiffLine } from "@/core/diff";
import { useI18n, type TranslationKey } from "@/core/i18n";
import { Badge } from "@/ui/primitives";
import { cn } from "@/ui/utils";

export interface DiffLineContext {
  file: UnifiedDiffFile;
  hunkIdx: number;
  lineIdx: number;
  line: UnifiedDiffLine;
}

export interface DiffViewProps {
  files: readonly UnifiedDiffFile[];
  testId?: string;
  fileTestIdPrefix?: string;
  className?: string;
  isLineSelectable?: (ctx: DiffLineContext) => boolean;
  isLineSelected?: (ctx: DiffLineContext) => boolean;
  isLineHighlighted?: (ctx: DiffLineContext) => boolean;
  lineActionTitle?: string;
  onLineSelect?: (ctx: DiffLineContext & { shiftKey: boolean }) => void;
  renderHunkActions?: (file: UnifiedDiffFile, hunk: UnifiedDiffHunk, hunkIdx: number) => ReactNode;
  renderFileActions?: (file: UnifiedDiffFile) => ReactNode;
  renderLineAccessory?: (ctx: DiffLineContext) => ReactNode;
  renderFileFooter?: (file: UnifiedDiffFile) => ReactNode;
}

const STATUS_LABEL_KEYS: Record<DiffFileStatus, TranslationKey> = {
  added: "review.statusAdded",
  modified: "review.statusModified",
  deleted: "review.statusDeleted",
  renamed: "review.statusRenamed",
  copied: "review.statusCopied",
  untracked: "review.statusUntracked",
  changed: "review.statusChanged",
};

function statusBadgeVariant(status: DiffFileStatus): "emerald" | "danger" | "cool" | "neutral" {
  switch (status) {
    case "added":
    case "untracked":
      return "emerald";
    case "deleted":
      return "danger";
    case "renamed":
    case "copied":
      return "cool";
    default:
      return "neutral";
  }
}

export function DiffView({
  files,
  testId,
  fileTestIdPrefix,
  className,
  isLineSelectable,
  isLineSelected,
  isLineHighlighted,
  lineActionTitle,
  onLineSelect,
  renderHunkActions,
  renderFileActions,
  renderLineAccessory,
  renderFileFooter,
}: DiffViewProps) {
  const { t } = useI18n();
  const [collapsedPaths, setCollapsedPaths] = useState<Record<string, boolean>>({});

  const toggleFile = (filePath: string) => {
    setCollapsedPaths((prev) => ({ ...prev, [filePath]: !prev[filePath] }));
  };

  return (
    <div data-testid={testId} className={cn("space-y-3", className)}>
      {files.map((file, fileIdx) => {
        const fileKey = `${file.path}#${fileIdx}`;
        const collapsed = Boolean(collapsedPaths[fileKey]);
        const footer = renderFileFooter?.(file);
        const actions = renderFileActions?.(file);

        return (
          <section
            key={fileKey}
            data-diff-file={file.path}
            data-testid={fileTestIdPrefix ? `${fileTestIdPrefix}${file.path}` : undefined}
            className="rounded-xl border border-hairline bg-elevated/40 overflow-clip"
          >
            {/* Sticky file header */}
            <div
              className={cn(
                "sticky top-0 z-10 flex items-center justify-between gap-2 px-3 py-2 bg-surface/95 backdrop-blur-sm",
                !collapsed && "border-b border-hairline",
              )}
            >
              <button
                type="button"
                aria-expanded={!collapsed}
                onClick={() => toggleFile(fileKey)}
                className="flex items-center gap-1.5 min-w-0 text-left flex-1"
              >
                {collapsed ? (
                  <ChevronRight className="h-3.5 w-3.5 text-ink-muted shrink-0" />
                ) : (
                  <ChevronDown className="h-3.5 w-3.5 text-ink-muted shrink-0" />
                )}
                <span
                  className="font-mono text-[12px] font-medium text-ink-primary truncate"
                  title={file.oldPath ? `${file.oldPath} → ${file.path}` : file.path}
                >
                  {file.path}
                </span>
                <Badge variant={statusBadgeVariant(file.status)} className="text-[10px] shrink-0">
                  {t(STATUS_LABEL_KEYS[file.status])}
                </Badge>
                {file.additions > 0 && (
                  <span className="font-mono text-[11px] text-accent-emerald shrink-0 tabular-nums">
                    +{file.additions}
                  </span>
                )}
                {file.deletions > 0 && (
                  <span className="font-mono text-[11px] text-accent-rose shrink-0 tabular-nums">
                    -{file.deletions}
                  </span>
                )}
              </button>

              {actions && <div className="flex items-center gap-1 shrink-0">{actions}</div>}
            </div>

            {!collapsed && (
              <div className="overflow-x-auto font-mono text-[11.5px] leading-relaxed">
                {file.hunks.length === 0 ? (
                  <div className="px-3 py-2.5 text-[12px] font-sans text-ink-muted">
                    {file.status === "untracked"
                      ? t("review.untrackedFileHint")
                      : t("review.binaryOrModeOnly")}
                  </div>
                ) : (
                  file.hunks.map((hunk, hunkIdx) => (
                    <div key={`${hunkIdx}-${hunk.header}`}>
                      <div className="px-3 py-1 bg-accent-cool/10 text-accent-cool border-y border-hairline/60 text-[11px] select-none">
                        <div className="flex items-center justify-between gap-2">
                          <span>{hunk.header}</span>{renderHunkActions?.(file, hunk, hunkIdx)}
                        </div>
                      </div>
                      {hunk.lines.map((line, lineIdx) => {
                        const ctx: DiffLineContext = { file, hunkIdx, lineIdx, line };
                        const isAdd = line.kind === "add";
                        const isDel = line.kind === "del";
                        const prefix = isAdd ? "+" : isDel ? "-" : " ";
                        const selectable = Boolean(onLineSelect) && (isLineSelectable ? isLineSelectable(ctx) : true);
                        const selected = isLineSelected ? isLineSelected(ctx) : false;
                        const highlighted = isLineHighlighted ? isLineHighlighted(ctx) : false;
                        const accessory = renderLineAccessory?.(ctx);

                        return (
                          <div key={`${hunkIdx}-${lineIdx}`}>
                            <div
                              data-diff-line=""
                              data-diff-kind={line.kind}
                              className={cn(
                                "flex items-stretch px-2 py-0.5 transition-colors hover:bg-subtle/70",
                                isAdd && "bg-accent-emerald/15 text-accent-emerald",
                                isDel && "bg-accent-rose/15 text-accent-rose",
                                !isAdd && !isDel && "text-ink-secondary",
                                selected && "ring-1 ring-inset ring-accent-warm/70 bg-accent-warm/10",
                              )}
                            >
                              {selectable && onLineSelect ? (
                                <button
                                  type="button"
                                  data-diff-gutter=""
                                  aria-pressed={selected}
                                  title={lineActionTitle}
                                  onClick={(e) => onLineSelect({ ...ctx, shiftKey: e.shiftKey })}
                                  className={cn(
                                    "inline-flex shrink-0 items-center select-none pr-2 text-[10.5px] tabular-nums transition-colors cursor-pointer rounded focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-accent-warm",
                                    highlighted
                                      ? "text-accent-warm font-semibold"
                                      : "text-ink-muted/80 hover:text-accent-warm",
                                  )}
                                >
                                  <span className="w-8 text-right pr-1.5">{line.oldLine ?? ""}</span>
                                  <span className="w-8 text-right">{line.newLine ?? ""}</span>
                                </button>
                              ) : (
                                <span
                                  className={cn(
                                    "inline-flex shrink-0 items-center select-none pr-2 text-[10.5px] tabular-nums",
                                    highlighted ? "text-accent-warm font-semibold" : "text-ink-muted/70",
                                  )}
                                >
                                  <span className="w-8 text-right pr-1.5">{line.oldLine ?? ""}</span>
                                  <span className="w-8 text-right">{line.newLine ?? ""}</span>
                                </span>
                              )}
                              <span className="w-4 shrink-0 select-none text-center opacity-75">
                                {prefix}
                              </span>
                              <span data-diff-code="" className="whitespace-pre flex-1 min-w-0 select-text">
                                {line.text || " "}
                              </span>
                            </div>
                            {accessory}
                          </div>
                        );
                      })}
                    </div>
                  ))
                )}

                {file.truncated && (
                  <div className="px-3 py-1.5 border-t border-hairline bg-subtle/40 text-[11px] font-sans text-ink-muted">
                    {t("review.diffTruncated")}
                  </div>
                )}

                {footer}
              </div>
            )}
          </section>
        );
      })}
    </div>
  );
}

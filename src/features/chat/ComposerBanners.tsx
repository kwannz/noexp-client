/**
 * 职责：渲染 Composer 输入框上方的状态与提示条（附件错误、暂存草稿恢复、提示词增强前后对比、运行阶段胶囊）。
 * 边界与依赖：归属 features/chat 内部子组件，仅依赖 core/i18n、core/bindings、ui/*，禁止跨 feature 或反向导入 app/。
 * 核心不变量：纯展示与局部展开态（showEnhanceDiff），草稿读写与清理全部经 props 回调交回 Composer 统一处理。
 */
import { useState } from "react";
import { AlertCircle, Check, RotateCcw, Wand2, X } from "lucide-react";
import type { RunPhase } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { getRunPhaseLabel, shouldShowComposerPhaseChip } from "@/ui/phase";
import { cn } from "@/ui/utils";

interface EnhancedPromptSnapshot {
  originalPrompt: string;
  enhancedPrompt: string;
}

interface ComposerBannersProps {
  attachmentError: string | null;
  onDismissAttachmentError: () => void;
  stashedDraft: string | null;
  onRestoreStashedDraft: () => void;
  onDismissStashedDraft: () => void;
  enhancedSnapshot: EnhancedPromptSnapshot | null;
  onUndoEnhance: () => void;
  onKeepEnhance: () => void;
  harnessPhase: RunPhase;
  phaseDetail: string | null;
  isStreaming: boolean;
}

export function ComposerBanners({
  attachmentError,
  onDismissAttachmentError,
  stashedDraft,
  onRestoreStashedDraft,
  onDismissStashedDraft,
  enhancedSnapshot,
  onUndoEnhance,
  onKeepEnhance,
  harnessPhase,
  phaseDetail,
  isStreaming,
}: ComposerBannersProps) {
  const { t } = useI18n();
  const [showEnhanceDiff, setShowEnhanceDiff] = useState(true);
  const showPhaseChip = shouldShowComposerPhaseChip(harnessPhase, isStreaming);
  const phaseLabel = getRunPhaseLabel(harnessPhase, { t });

  return (
    <>
      {/* Attachment Validation / Read Error Banner (D-13) */}
      {attachmentError && (
        <div
          role="alert"
          className="mb-2 flex items-start justify-between gap-2 rounded-xl bg-[var(--bg-danger-surface)] border border-accent-rose/40 px-3 py-2 text-[11.5px] text-accent-rose shadow-sm animate-surface-enter"
        >
          <div className="flex items-start gap-1.5 min-w-0">
            <AlertCircle className="h-3.5 w-3.5 shrink-0 mt-0.5" />
            <span className="leading-snug">{attachmentError}</span>
          </div>
          <button
            type="button"
            onClick={onDismissAttachmentError}
            aria-label={t("common.close")}
            className="p-0.5 rounded text-accent-rose/80 hover:text-accent-rose transition-colors shrink-0"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      {/* Stashed Draft Restore Banner (D-03) */}
      {stashedDraft && (
        <div
          role="status"
          aria-live="polite"
          className="mb-2 flex items-center justify-between gap-2 rounded-xl bg-surface border border-accent-warm/40 px-3 py-1.5 text-[11.5px] shadow-sm animate-surface-enter"
        >
          <span className="text-ink-secondary truncate">
            {t("chat.previousDraftSaved")}
          </span>
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={onRestoreStashedDraft}
              className="inline-flex items-center gap-1 h-6 px-2 rounded-md bg-[var(--accent-warm-soft)] text-accent-warm font-medium hover:opacity-90 transition-opacity"
            >
              <RotateCcw className="h-3 w-3" />
              <span>{t("chat.restoreDraft")}</span>
            </button>
            <button
              type="button"
              onClick={onDismissStashedDraft}
              aria-label={t("common.close")}
              className="p-0.5 rounded text-ink-muted hover:text-ink-primary transition-colors"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      )}

      {/* Prompt Enhancement Before/After Comparison Preview & Undo (Section 6.4 / T-08 / D-08) */}
      {enhancedSnapshot && (
        <div
          role="status"
          aria-live="polite"
          data-testid="enhance-compare-card"
          className="mb-2 rounded-xl bg-surface border border-accent-warm/40 px-3 py-2 text-[11.5px] shadow-sm animate-surface-enter space-y-2"
        >
          <div className="flex items-center justify-between gap-2">
            <span className="inline-flex items-center gap-1.5 text-ink-secondary truncate">
              <Wand2 className="h-3.5 w-3.5 text-accent-warm shrink-0" />
              <span className="truncate font-medium text-ink-primary">
                {t("chat.promptEnhancedGateway")}
              </span>
            </span>
            <div className="flex items-center gap-1.5 shrink-0">
              <button
                type="button"
                onClick={() => setShowEnhanceDiff((prev) => !prev)}
                className="inline-flex items-center h-6 px-2 rounded-md border border-hairline bg-elevated/60 text-ink-secondary hover:text-ink-primary transition-colors"
              >
                {showEnhanceDiff ? t("chat.enhanceHideDiff") : t("chat.enhanceShowDiff")}
              </button>
              <button
                type="button"
                onClick={() => {
                  onUndoEnhance();
                  setShowEnhanceDiff(true);
                }}
                className="inline-flex items-center gap-1 h-6 px-2 rounded-md bg-[var(--accent-warm-soft)] text-accent-warm font-medium hover:opacity-90 transition-opacity"
              >
                <RotateCcw className="h-3 w-3" />
                <span>{t("chat.undoEnhance")}</span>
              </button>
              <button
                type="button"
                onClick={() => {
                  onKeepEnhance();
                  setShowEnhanceDiff(true);
                }}
                className="inline-flex items-center gap-1 h-6 px-2 rounded-md bg-subtle text-ink-primary hover:bg-elevated transition-colors"
              >
                <Check className="h-3 w-3" />
                <span>{t("chat.enhanceKeep")}</span>
              </button>
            </div>
          </div>
          {showEnhanceDiff && (
            <div className="grid grid-cols-1 sm:grid-cols-2 gap-2 pt-1 border-t border-hairline">
              <div className="rounded-lg bg-subtle/60 border border-hairline px-2.5 py-1.5 min-w-0">
                <div className="text-[10px] font-medium uppercase tracking-wider text-ink-muted mb-1">
                  {t("chat.enhanceCompareOriginal")}
                </div>
                <pre className="whitespace-pre-wrap break-words font-sans text-[11px] leading-relaxed text-ink-secondary max-h-28 overflow-y-auto">
                  {enhancedSnapshot.originalPrompt}
                </pre>
              </div>
              <div className="rounded-lg bg-[var(--accent-warm-soft)]/30 border border-accent-warm/25 px-2.5 py-1.5 min-w-0">
                <div className="text-[10px] font-medium uppercase tracking-wider text-accent-warm mb-1">
                  {t("chat.enhanceCompareImproved")}
                </div>
                <pre className="whitespace-pre-wrap break-words font-sans text-[11px] leading-relaxed text-ink-primary max-h-28 overflow-y-auto">
                  {enhancedSnapshot.enhancedPrompt}
                </pre>
              </div>
            </div>
          )}
        </div>
      )}

      {/* Live Phase Status Chip */}
      {showPhaseChip && (
        <div className="mb-2 flex items-center justify-between px-1 animate-surface-enter">
          <div className="inline-flex items-center gap-2 rounded-full bg-surface border border-hairline px-2.5 py-1 text-[11px] shadow-sm">
            <span
              className={cn(
                "h-1.5 w-1.5 rounded-full",
                harnessPhase === "awaiting_approval"
                  ? "bg-accent-rose animate-pulse"
                  : harnessPhase === "failed" || harnessPhase === "cancelled"
                    ? "bg-accent-rose"
                    : harnessPhase === "interrupted"
                      ? "bg-accent-warm"
                      : "bg-accent-warm animate-breath-glow",
              )}
            />
            <span className="font-medium text-ink-primary">
              {phaseLabel}
            </span>
            {phaseDetail && phaseDetail !== "Generation cancelled by user" && (
              <span className="text-ink-muted truncate max-w-[340px]">
                · {phaseDetail}
              </span>
            )}
          </div>
        </div>
      )}
    </>
  );
}

/**
 * 职责：审查面板内的可折叠检查点管理区块，支持手动命名创建检查点与带可选截断对话的二步回滚确认。
 * 边界与依赖：位于 `src/features/review/`，仅消费 `ReviewPane` 传入的检查点列表与回调，无跨 feature 依赖。
 * 核心不变量/约束：回滚操作强制经由二步确认框执行；回车创建受 `isImeComposing` 保护，防止中文输入法组合态误提交。
 */
import { useState } from "react";
import {
  AlertTriangle,
  BookmarkPlus,
  ChevronDown,
  ChevronRight,
  GitCommitHorizontal,
  History,
  Loader2,
  RotateCcw,
} from "lucide-react";
import type { GitCheckpoint } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { Button } from "@/ui/primitives";

interface CheckpointsSectionProps {
  conversationId: string | null;
  checkpoints: readonly GitCheckpoint[];
  mutating: boolean;
  onCreateCheckpoint: (label: string) => Promise<boolean>;
  onRollbackCheckpoint: (checkpointId: string, truncateConversation: boolean) => Promise<boolean>;
}

export function CheckpointsSection({
  conversationId,
  checkpoints,
  mutating,
  onCreateCheckpoint,
  onRollbackCheckpoint,
}: CheckpointsSectionProps) {
  const { t } = useI18n();
  const [expanded, setExpanded] = useState(false);
  const [label, setLabel] = useState("");
  const [pendingRollbackId, setPendingRollbackId] = useState<string | null>(null);
  const [truncateChat, setTruncateChat] = useState(false);

  const handleCreate = async () => {
    if (!conversationId || !label.trim() || mutating) return;
    const ok = await onCreateCheckpoint(label.trim());
    if (ok) setLabel("");
  };

  const handleConfirmRollback = async (checkpointId: string) => {
    if (!conversationId || mutating) return;
    const ok = await onRollbackCheckpoint(checkpointId, truncateChat);
    if (ok) {
      setPendingRollbackId(null);
      setTruncateChat(false);
    }
  };

  return (
    <section
      data-testid="review-checkpoints-section"
      className="rounded-xl border border-hairline bg-elevated/30 overflow-hidden"
    >
      <button
        type="button"
        data-testid="review-checkpoints-toggle"
        aria-expanded={expanded}
        onClick={() => setExpanded((prev) => !prev)}
        className="w-full flex items-center justify-between gap-2 px-3 py-2 text-left text-[12px] font-medium text-ink-primary hover:bg-subtle transition-colors"
      >
        <span className="flex items-center gap-1.5 min-w-0">
          {expanded ? (
            <ChevronDown className="h-3.5 w-3.5 text-ink-muted shrink-0" />
          ) : (
            <ChevronRight className="h-3.5 w-3.5 text-ink-muted shrink-0" />
          )}
          <History className="h-3.5 w-3.5 text-ink-muted shrink-0" />
          <span className="truncate">
            {t("workspace.tabCheckpoints", { count: checkpoints.length })}
          </span>
        </span>
      </button>

      {expanded && (
        <div className="border-t border-hairline px-3 py-2.5 space-y-3">
          <div className="flex items-center gap-2">
            <input
              type="text"
              data-testid="checkpoint-label-input"
              value={label}
              onChange={(e) => setLabel(e.target.value)}
              onKeyDown={(e) => {
                if (isImeComposing(e)) return;
                if (e.key === "Enter") {
                  e.preventDefault();
                  void handleCreate();
                }
              }}
              placeholder={t("workspace.checkpointLabelPlaceholder")}
              className="flex-1 min-w-0 h-8 rounded-lg border border-hairline bg-surface px-2.5 text-[12px] text-ink-primary placeholder:text-ink-muted focus:border-accent-warm/50 focus:outline-none"
            />
            <Button
              type="button"
              variant="accent"
              size="sm"
              data-testid="checkpoint-create-button"
              disabled={!conversationId || !label.trim() || mutating}
              onClick={() => void handleCreate()}
            >
              <BookmarkPlus className="h-3.5 w-3.5" />
              <span>{t("workspace.checkpointCreate")}</span>
            </Button>
          </div>

          {checkpoints.length === 0 ? (
            <div className="rounded-lg border border-hairline bg-surface/60 px-3 py-5 text-center text-[12px] text-ink-muted">
              {t("workspace.checkpointEmpty")}
            </div>
          ) : (
            <div className="space-y-2">
              {checkpoints.map((cp) => {
                const isConfirming = pendingRollbackId === cp.id;
                return (
                  <div
                    key={cp.id}
                    data-testid={`checkpoint-item-${cp.id}`}
                    className="rounded-lg border border-hairline bg-surface/70 p-2.5 space-y-2"
                  >
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0 space-y-0.5">
                        <div className="flex items-center gap-1.5">
                          <GitCommitHorizontal className="h-3.5 w-3.5 text-accent-cool shrink-0" />
                          <span className="text-[12.5px] font-medium text-ink-primary truncate">
                            {cp.label}
                          </span>
                        </div>
                        <div className="flex flex-wrap items-center gap-2 text-[11px] text-ink-muted">
                          <span className="font-mono">{cp.snapshotRef.slice(0, 10)}</span>
                          <span>{t("workspace.changedFiles", { count: cp.filesChanged })}</span>
                          <span>{cp.createdAt}</span>
                        </div>
                      </div>

                      {!isConfirming && (
                        <Button
                          type="button"
                          variant="outline"
                          size="xs"
                          data-testid="checkpoint-rollback-trigger"
                          disabled={mutating}
                          onClick={() => {
                            setPendingRollbackId(cp.id);
                            setTruncateChat(false);
                          }}
                        >
                          <RotateCcw className="h-3 w-3" />
                          <span>{t("workspace.rollbackButton")}</span>
                        </Button>
                      )}
                    </div>

                    {isConfirming && (
                      <div
                        data-testid="checkpoint-rollback-confirm-box"
                        className="rounded-lg border border-accent-rose/40 bg-[var(--accent-rose-soft)] px-3 py-2 space-y-2"
                      >
                        <div className="flex items-center gap-1.5 text-[11.5px] font-medium text-accent-rose">
                          <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                          <span>{t("workspace.rollbackConfirmTitle")}</span>
                        </div>
                        <div className="flex flex-wrap items-center justify-between gap-2">
                          <label className="flex items-center gap-1.5 text-[11px] text-ink-secondary cursor-pointer">
                            <input
                              type="checkbox"
                              checked={truncateChat}
                              onChange={(e) => setTruncateChat(e.target.checked)}
                              className="rounded border-hairline"
                            />
                            <span>{t("review.alsoTruncateChat")}</span>
                          </label>
                          <div className="flex items-center gap-1.5">
                            <Button
                              type="button"
                              variant="ghost"
                              size="xs"
                              data-testid="checkpoint-rollback-cancel"
                              disabled={mutating}
                              onClick={() => setPendingRollbackId(null)}
                            >
                              {t("workspace.rollbackCancel")}
                            </Button>
                            <Button
                              type="button"
                              variant="danger"
                              size="xs"
                              data-testid="checkpoint-rollback-confirm"
                              disabled={mutating}
                              onClick={() => void handleConfirmRollback(cp.id)}
                            >
                              {mutating ? (
                                <Loader2 className="h-3 w-3 animate-spin" />
                              ) : (
                                <RotateCcw className="h-3 w-3" />
                              )}
                              <span>{t("workspace.rollbackConfirmAction")}</span>
                            </Button>
                          </div>
                        </div>
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}
    </section>
  );
}

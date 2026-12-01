import { useState } from "react";
import {
  AlertTriangle,
  Check,
  Clock,
  Pencil,
  Play,
  Trash2,
  X,
  Zap,
} from "lucide-react";
import type { MessageQueueSnapshot, QueuedMessage } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { Tooltip } from "@/ui/primitives";

interface MessageQueueBarProps {
  queue: MessageQueueSnapshot | null;
  isStreaming: boolean;
  onUpdate: (messageId: string, content: string) => Promise<void>;
  onDelete: (messageId: string) => Promise<void>;
  onInjectNow: (item: QueuedMessage) => Promise<void>;
  onResume: () => Promise<void>;
  onClear: () => Promise<void>;
}

export function MessageQueueBar({
  queue,
  isStreaming,
  onUpdate,
  onDelete,
  onInjectNow,
  onResume,
  onClear,
}: MessageQueueBarProps) {
  const { t } = useI18n();
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState("");
  const [busyId, setBusyId] = useState<string | null>(null);

  if (!queue || queue.items.length === 0) {
    return null;
  }

  const pendingItems = queue.items.filter((i) => i.status === "pending");

  const startEdit = (item: QueuedMessage) => {
    setEditingId(item.id);
    setEditDraft(item.content);
  };

  const commitEdit = async (id: string) => {
    const trimmed = editDraft.trim();
    if (!trimmed) return;
    setBusyId(id);
    try {
      await onUpdate(id, trimmed);
      setEditingId(null);
    } finally {
      setBusyId(null);
    }
  };

  return (
    <div
      data-testid="message-queue-bar"
      className="mb-2 rounded-xl bg-surface border border-hairline shadow-sm overflow-hidden animate-surface-enter"
    >
      {/* Paused banner when previous run failed or was cancelled */}
      {queue.paused && pendingItems.length > 0 && (
        <div
          role="status"
          data-testid="queue-paused-banner"
          className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 bg-[var(--accent-warm-soft)]/50 border-b border-accent-warm/30 text-[11.5px]"
        >
          <div className="flex items-center gap-1.5 min-w-0 text-ink-primary">
            <AlertTriangle className="h-3.5 w-3.5 text-accent-warm shrink-0" />
            <span className="font-medium truncate">
              {t("queue.pausedBannerTitle")}
            </span>
            {queue.pauseReason && (
              <span className="text-ink-muted truncate hidden sm:inline">
                · {queue.pauseReason === "input_delivery_unconfirmed" ? t("queue.deliveryUnconfirmed") : queue.pauseReason}
              </span>
            )}
          </div>
          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              onClick={() => void onResume()}
              className="inline-flex items-center gap-1 h-6 px-2.5 rounded-md bg-accent-warm text-accent-warm-ink font-medium hover:opacity-90 transition-opacity"
            >
              <Play className="h-3 w-3" />
              <span>{t("queue.resumeButton")}</span>
            </button>
            <button
              type="button"
              onClick={() => void onClear()}
              className="inline-flex items-center gap-1 h-6 px-2 rounded-md border border-hairline bg-surface text-ink-secondary hover:text-accent-rose hover:border-accent-rose/40 transition-colors"
            >
              <Trash2 className="h-3 w-3" />
              <span>{t("queue.clearButton")}</span>
            </button>
          </div>
        </div>
      )}

      {/* Header */}
      <div className="flex items-center justify-between px-3 py-1.5 border-b border-hairline/70 text-[11px] text-ink-muted">
        <span className="inline-flex items-center gap-1.5 font-medium text-ink-secondary">
          <Clock className="h-3 w-3 text-accent-warm" />
          <span>{t("queue.headerTitle", { count: queue.items.length })}</span>
        </span>
        {pendingItems.length > 1 && (
          <button
            type="button"
            onClick={() => void onClear()}
            className="text-[10.5px] text-ink-muted hover:text-accent-rose transition-colors"
          >
            {t("queue.clearAll")}
          </button>
        )}
      </div>

      {/* Queued items list */}
      <div className="divide-y divide-hairline/60 max-h-40 overflow-y-auto">
        {queue.items.map((item, idx) => {
          const isEditing = editingId === item.id;
          const isPending = item.status === "pending";
          const isBusy = busyId === item.id;

          return (
            <div
              key={item.id}
              data-testid="queued-message-item"
              className="flex items-center justify-between gap-2 px-3 py-1.5 text-[12px]"
            >
              <div className="flex items-center gap-2 min-w-0 flex-1">
                <span className="font-mono text-[10px] text-ink-muted shrink-0">
                  #{idx + 1}
                </span>
                {isEditing ? (
                  <input
                    type="text"
                    value={editDraft}
                    onChange={(e) => setEditDraft(e.target.value)}
                    onKeyDown={(e) => {
                      if (isImeComposing(e)) return;
                      if (e.key === "Enter") {
                        e.preventDefault();
                        void commitEdit(item.id);
                      } else if (e.key === "Escape") {
                        setEditingId(null);
                      }
                    }}
                    autoFocus
                    className="flex-1 min-w-0 h-6 px-2 rounded-md bg-canvas border border-strong text-[12px] text-ink-primary focus:outline-none"
                  />
                ) : (
                  <span className="truncate text-ink-primary">
                    {item.content}
                  </span>
                )}
              </div>

              <div className="flex items-center gap-1 shrink-0">
                {isEditing ? (
                  <>
                    <button
                      type="button"
                      disabled={isBusy || !editDraft.trim()}
                      onClick={() => void commitEdit(item.id)}
                      aria-label={t("queue.saveEditAria")}
                      className="inline-flex items-center justify-center h-6 w-6 rounded-md bg-accent-warm text-accent-warm-ink hover:opacity-90 disabled:opacity-40"
                    >
                      <Check className="h-3 w-3" />
                    </button>
                    <button
                      type="button"
                      onClick={() => setEditingId(null)}
                      aria-label={t("queue.cancelEditAria")}
                      className="inline-flex items-center justify-center h-6 w-6 rounded-md text-ink-muted hover:text-ink-primary hover:bg-subtle"
                    >
                      <X className="h-3 w-3" />
                    </button>
                  </>
                ) : isPending ? (
                  <>
                    {isStreaming && (
                      <Tooltip label={t("queue.injectNowTooltip")} side="top">
                        <button
                          type="button"
                          disabled={isBusy}
                          onClick={() => void onInjectNow(item)}
                          className="inline-flex items-center gap-1 h-6 px-2 rounded-md bg-[var(--accent-cool-soft)] text-accent-cool border border-accent-cool/30 text-[11px] font-medium hover:opacity-90 transition-opacity"
                        >
                          <Zap className="h-3 w-3" />
                          <span>{t("queue.injectNow")}</span>
                        </button>
                      </Tooltip>
                    )}
                    <Tooltip label={t("queue.editTooltip")} side="top">
                      <button
                        type="button"
                        disabled={isBusy}
                        onClick={() => startEdit(item)}
                        aria-label={t("queue.editTooltip")}
                        className="inline-flex items-center justify-center h-6 w-6 rounded-md text-ink-muted hover:text-ink-primary hover:bg-subtle"
                      >
                        <Pencil className="h-3 w-3" />
                      </button>
                    </Tooltip>
                    <Tooltip label={t("queue.deleteTooltip")} side="top">
                      <button
                        type="button"
                        disabled={isBusy}
                        onClick={() => void onDelete(item.id)}
                        aria-label={t("queue.deleteTooltip")}
                        className="inline-flex items-center justify-center h-6 w-6 rounded-md text-ink-muted hover:text-accent-rose hover:bg-subtle"
                      >
                        <Trash2 className="h-3 w-3" />
                      </button>
                    </Tooltip>
                  </>
                ) : (
                  <span className="text-[10.5px] font-mono text-accent-warm">
                    {t(item.status === "awaiting_confirmation" ? "queue.awaitingConfirmation" : "queue.dispatchedBadge")}
                  </span>
                )}
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}

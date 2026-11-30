import { useEffect, useMemo, useRef, useState } from "react";
import { ChevronDown, RefreshCw } from "lucide-react";
import type { ModelSpec } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { isImeComposing } from "@/ui/ime";
import { cn, formatMultiplier } from "@/ui/utils";
import { Tooltip } from "@/ui/primitives";
import {
  resolveQuickRetryModel,
  resolveRetryEnterModel,
} from "@/features/chat/retryLogic";

export function RetryModelPopover({
  models,
  currentModel,
  onSelect,
  onOpenChange,
}: {
  models: ModelSpec[];
  currentModel: string | null;
  onSelect: (modelId: string) => void;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const wrapRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  const updateOpen = (next: boolean) => {
    setOpen(next);
    if (!next) setFilter("");
    onOpenChange(next);
  };

  useEffect(() => {
    if (!open) return;
    const raf = requestAnimationFrame(() => inputRef.current?.focus());
    const onDocClick = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        updateOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        updateOpen(false);
      }
    };
    document.addEventListener("mousedown", onDocClick);
    window.addEventListener("keydown", onKey, true);
    return () => {
      cancelAnimationFrame(raf);
      document.removeEventListener("mousedown", onDocClick);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  const trimmed = filter.trim();
  const filteredModels = useMemo(() => {
    if (!trimmed) return models;
    const q = trimmed.toLowerCase();
    return models.filter(
      (m) =>
        m.id.toLowerCase().includes(q) ||
        m.name.toLowerCase().includes(q) ||
        m.provider.toLowerCase().includes(q),
    );
  }, [models, trimmed]);

  const hasExact = useMemo(
    () =>
      !trimmed ||
      models.some((m) => m.id.toLowerCase() === trimmed.toLowerCase()),
    [models, trimmed],
  );

  const handleSelectModel = (modelId: string) => {
    const clean = modelId.trim();
    if (!clean) return;
    updateOpen(false);
    onSelect(clean);
  };

  const quickRetryModelId = resolveQuickRetryModel(currentModel, models);

  return (
    <div ref={wrapRef} className="relative inline-flex items-center">
      <Tooltip
        label={
          quickRetryModelId
            ? t("chat.retryWithModel", { model: quickRetryModelId })
            : t("chat.retry")
        }
        side="top"
      >
        <button
          type="button"
          onClick={() => {
            if (quickRetryModelId) {
              handleSelectModel(quickRetryModelId);
            } else {
              updateOpen(!open);
            }
          }}
          className="inline-flex items-center gap-1 h-6 pl-2 pr-1.5 rounded-l-md text-[11px] text-ink-secondary hover:text-ink-primary hover:bg-subtle transition-all duration-[140ms] active:scale-[0.97]"
        >
          <RefreshCw className="h-3 w-3" />
          <span>{t("chat.retry")}</span>
        </button>
      </Tooltip>
      <Tooltip label={t("chat.switchModelRetry")} side="top">
        <button
          type="button"
          onClick={() => updateOpen(!open)}
          aria-label={t("chat.switchModelRetry")}
          aria-expanded={open}
          aria-haspopup="menu"
          className="inline-flex items-center justify-center h-6 w-5 rounded-r-md text-ink-secondary hover:text-ink-primary hover:bg-subtle transition-all duration-[140ms] active:scale-[0.97]"
        >
          <ChevronDown
            className={cn(
              "h-2.5 w-2.5 opacity-70 transition-transform duration-[180ms] ease-spring",
              open && "rotate-180",
            )}
          />
        </button>
      </Tooltip>

      {open && (
        <div className="absolute left-0 bottom-full mb-1.5 z-40 w-[268px] rounded-xl bg-surface border border-hairline shadow-popover p-1.5 space-y-1 animate-surface-enter">
          <div className="px-1.5 pt-1 text-[10px] uppercase tracking-wider text-ink-muted">
            {t("chat.switchModelRetry")}
          </div>
          <div className="px-1">
            <input
              ref={inputRef}
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              onKeyDown={(e) => {
                if (isImeComposing(e)) return;
                if (e.key === "Enter") {
                  e.preventDefault();
                  const targetModelId = resolveRetryEnterModel(filteredModels);
                  if (targetModelId) {
                    handleSelectModel(targetModelId);
                  }
                }
              }}
              placeholder={t("chat.filterModelPlaceholder")}
              className="w-full h-7 px-2 rounded-lg bg-canvas border border-hairline font-mono text-[11px] text-ink-primary placeholder:text-ink-muted focus:outline-none focus:border-accent-warm/60"
            />
          </div>
          <div className="max-h-[220px] overflow-y-auto space-y-0.5">
            {filteredModels.map((m) => (
              <button
                key={m.id}
                type="button"
                onClick={() => handleSelectModel(m.id)}
                className="w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-lg text-left text-[12px] text-ink-primary hover:bg-subtle transition-colors"
              >
                <div className="min-w-0">
                  <div className="truncate flex items-center gap-1.5">
                    <span className="truncate">{m.name}</span>
                    {m.id === currentModel && (
                      <span className="text-[10px] text-ink-muted shrink-0">
                        {t("chat.sameModel")}
                      </span>
                    )}
                  </div>
                  <div className="font-mono text-[10px] text-ink-muted truncate">
                    {m.id}
                  </div>
                </div>
                <span className="font-mono text-[10.5px] tabular-nums text-accent-warm shrink-0">
                  {formatMultiplier(m.billingMultiplier)}
                </span>
              </button>
            ))}

            {trimmed && !hasExact && (
              <button
                type="button"
                onClick={() => handleSelectModel(trimmed)}
                className="w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-lg text-left text-[11.5px] bg-subtle/80 hover:bg-elevated border border-accent-warm/30 text-ink-primary transition-colors"
              >
                <span className="truncate">
                  {t("chat.useCustomModelId")}{" "}
                  <span className="font-mono text-accent-warm">{trimmed}</span>
                </span>
              </button>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

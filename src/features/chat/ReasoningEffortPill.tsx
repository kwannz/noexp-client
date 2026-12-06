import { useRef, useState } from "react";
import { Brain, ChevronDown } from "lucide-react";
import type { ModelSpec, ReasoningEffort } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { availableReasoningEfforts } from "@/core/models";
import { ReasoningMetadataNotice } from "@/ui/ReasoningMetadataNotice";
import { Tooltip, useDismissPopover } from "@/ui/primitives";
import { cn } from "@/ui/utils";

export interface ReasoningEffortPillProps {
  model?: ModelSpec;
  effort: ReasoningEffort;
  onChange?: (effort: ReasoningEffort) => void;
  dismissSignal?: boolean;
}

export function ReasoningEffortPill({
  model,
  effort,
  onChange,
  dismissSignal = false,
}: ReasoningEffortPillProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);

  useDismissPopover(open, () => setOpen(false), wrapRef, dismissSignal);

  return (
    <div ref={wrapRef} className="relative">
      <Tooltip
        label={t("effort.pillTooltip", { effort: t(`effort.${effort}`) })}
        side="top"
      >
        <button
          type="button"
          data-testid="reasoning-effort-pill"
          data-reasoning-effort={effort}
          aria-expanded={open}
          disabled={!onChange}
          onClick={() => setOpen((v) => !v)}
          className={cn(
            "inline-flex items-center gap-1 h-7 px-2 rounded-lg text-xs font-medium transition-colors disabled:opacity-45 disabled:cursor-default focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
            effort === "default"
              ? "text-ink-secondary hover:bg-subtle hover:text-ink-primary"
              : "bg-[var(--accent-warm-soft)] text-accent-warm",
          )}
        >
          <Brain className="h-3.5 w-3.5 shrink-0" strokeWidth={1.6} />
          <span>{t(`effort.${effort}`)}</span>
          <ChevronDown className="h-3 w-3 opacity-60 shrink-0" />
        </button>
      </Tooltip>
      {open && (
        <div
          data-testid="reasoning-effort-menu"
          className="fixed inset-x-3 bottom-[88px] z-40 sm:absolute sm:inset-x-auto sm:bottom-9 sm:left-0 sm:z-30 sm:w-44 max-w-[calc(100vw-24px)] rounded-xl border border-hairline bg-surface p-1.5 shadow-popover space-y-0.5"
        >
          <div className="px-2 py-1 text-[10.5px] font-semibold text-ink-muted">
            {t("effort.selectorTitle")}
          </div>
          <ReasoningMetadataNotice model={model} effort={effort} />
          {availableReasoningEfforts(model).map((opt) => (
            <button
              key={opt}
              type="button"
              data-testid={`reasoning-effort-option-${opt}`}
              onClick={() => {
                onChange?.(opt);
                setOpen(false);
              }}
              className={cn(
                "w-full rounded-lg px-2 py-1.5 text-left text-[11.5px] font-medium transition-colors",
                opt === effort
                  ? "bg-elevated text-ink-primary border border-accent-warm/40"
                  : "hover:bg-subtle text-ink-secondary",
              )}
            >
              {t(`effort.${opt}`)}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

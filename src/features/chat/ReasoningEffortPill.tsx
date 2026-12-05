import { useState } from "react";
import { Brain } from "lucide-react";
import type { ModelSpec, ReasoningEffort } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { availableReasoningEfforts } from "@/core/models";
import { ReasoningMetadataNotice } from "@/ui/ReasoningMetadataNotice";
import { Tooltip } from "@/ui/primitives";
import { cn } from "@/ui/utils";

export interface ReasoningEffortPillProps {
  model?: ModelSpec;
  effort: ReasoningEffort;
  onChange?: (effort: ReasoningEffort) => void;
}

export function ReasoningEffortPill({
  model,
  effort,
  onChange,
}: ReasoningEffortPillProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);

  return (
    <div className="relative">
      <Tooltip
        label={t("effort.pillTooltip", { effort: t(`effort.${effort}`) })}
        side="top"
      >
        <button
          type="button"
          data-testid="reasoning-effort-pill"
          data-reasoning-effort={effort}
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
          className={cn(
            "inline-flex items-center gap-1 h-8 px-2 rounded-md text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
            effort === "default"
              ? "text-ink-secondary hover:bg-subtle hover:text-ink-primary"
              : "bg-[var(--accent-warm-soft)] text-accent-warm",
          )}
        >
          <Brain className="h-3 w-3 shrink-0" />
          <span>{t(`effort.${effort}`)}</span>
        </button>
      </Tooltip>
      {open && (
        <div
          data-testid="reasoning-effort-menu"
          className="absolute bottom-9 left-0 z-30 w-40 rounded-xl border border-hairline bg-surface p-1.5 shadow-popover space-y-0.5"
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

import { useState } from "react";
import { Brain } from "lucide-react";
import type { ModelSpec, ReasoningEffort } from "@/core/bindings";
import { useI18n } from "@/core/i18n";
import { clampReasoningEffort, getSupportedEfforts } from "@/core/models";
import { Tooltip } from "@/ui/primitives";
import { cn } from "@/ui/utils";

export interface ReasoningEffortPillProps {
  activeModel: ModelSpec | null;
  effort: ReasoningEffort;
  onChange?: (effort: ReasoningEffort) => void;
}

export function ReasoningEffortPill({
  activeModel,
  effort,
  onChange,
}: ReasoningEffortPillProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);

  const supported = getSupportedEfforts(activeModel);
  if (supported.length <= 1) return null;

  const effective = clampReasoningEffort(effort, supported);

  return (
    <div className="relative">
      <Tooltip
        label={t("effort.pillTooltip", { effort: t(`effort.${effective}`) })}
        side="top"
      >
        <button
          type="button"
          data-testid="reasoning-effort-pill"
          data-reasoning-effort={effective}
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
          className={cn(
            "inline-flex items-center gap-1 h-7 px-2 rounded-lg text-[11px] font-medium border transition-colors",
            effective === "default"
              ? "bg-elevated/60 text-ink-secondary border-hairline hover:text-ink-primary"
              : "bg-[var(--accent-warm-soft)] text-accent-warm border-accent-warm/40",
          )}
        >
          <Brain className="h-3 w-3 shrink-0" />
          <span>{t(`effort.${effective}`)}</span>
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
          {supported.map((opt) => (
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
                opt === effective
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

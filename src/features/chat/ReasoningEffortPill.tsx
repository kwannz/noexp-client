/**
 * 职责：底部编辑栏推理强度切换胶囊（`ReasoningEffortPill`）。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `@/core/models`、`@/ui/ReasoningMetadataNotice` 与 `@/ui/primitives`。
 * 核心不变量/约束：视口上半区自动向下展开防顶裁；外部点击或 `Escape` 自动收起；零 `as` 断言。
 */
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
  const openBelow =
    typeof window !== "undefined" &&
    wrapRef.current !== null &&
    wrapRef.current.getBoundingClientRect().top < window.innerHeight * 0.48;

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
          className={cn(
            "fixed inset-x-3 bottom-[88px] z-40 sm:absolute sm:inset-x-auto sm:left-0 sm:z-30 sm:w-44 max-w-[calc(100vw-24px)] rounded-xl border border-hairline bg-surface p-1.5 shadow-popover space-y-0.5",
            openBelow ? "sm:bottom-auto sm:top-9" : "sm:top-auto sm:bottom-9",
          )}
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

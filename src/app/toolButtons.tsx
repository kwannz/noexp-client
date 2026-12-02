/**
 * UI-04: each button tool as the tool registry renders it. TopNav draws one of these for every
 * registry tool whose entry is "topnav-button", the sidebar's bottom row one for every
 * "sidebar-footer" tool; each button shows its own live signal
 * (the context usage figure, the running background task count) read from the stores.
 */
import { useI18n } from "@/core/i18n";
import { useChatStore } from "@/features/chat/store";
import { resolveBudgetWindowDisplay } from "@/features/context/contextLogic";
import { BackgroundTasksPill } from "@/features/workflows/BackgroundTasksPill";
import { PRESS_TRANSITION } from "@/ui/motion";
import { Button, Tooltip } from "@/ui/primitives";
import { cn, formatContextWindow, formatShortcut, formatTokens } from "@/ui/utils";
import { selectActiveConversationId, useShellStore } from "@/app/shellStore";
import type { ButtonDrawerTool } from "@/app/toolRegistry";

export interface TopNavButtonProps {
  tool: ButtonDrawerTool;
  /** Its drawer is the open one. */
  active: boolean;
  onClick: () => void;
  /** Where its tooltip opens; the sidebar's bottom row needs it above the button. */
  tooltipSide?: "top" | "bottom";
}

/** The context budget's single entry; its usage figure shows once the task has context (U-03). */
export function BudgetButton({ tool, active, onClick }: TopNavButtonProps) {
  const { t } = useI18n();
  const conversationId = useShellStore(selectActiveConversationId);
  const tree = useChatStore((s) => (conversationId ? s.trees[conversationId] ?? null : null));
  const budget = tree?.budget ?? null;
  const hasMessages = (tree?.activePath.length ?? 0) > 0;
  const totalTokens = hasMessages ? budget?.totalContextTokens ?? 0 : 0;
  const utilPct = budget?.utilizationPct ?? 0;
  const compactLabel = totalTokens > 0 ? `${Math.max(1, Math.round(utilPct))}%` : null;
  const usageLabel =
    totalTokens > 0
      ? utilPct >= 50 && budget
        ? `${formatTokens(budget.totalContextTokens)}/${formatContextWindow(budget.contextWindow)} (${Math.round(utilPct)}%)`
        : `${Math.max(1, Math.round(utilPct))}%`
      : null;
  const ariaLabel = usageLabel ? `${t("nav.toggleBudgetAria")} ${usageLabel}` : t("nav.toggleBudgetAria");
  const utilColor = utilPct >= 80 ? "text-accent-rose" : utilPct >= 50 ? "text-accent-warm" : "text-ink-muted";
  const tooltip = budget
    ? t(resolveBudgetWindowDisplay(budget).systemProtocolMeasured ? "nav.contextTooltip" : "nav.contextTooltipNoSystem", {
        used: formatTokens(budget.totalContextTokens),
        total: formatContextWindow(budget.contextWindow),
        pct: utilPct.toFixed(1),
      })
    : t(tool.labelKey);
  const Icon = tool.icon;
  return (
    <Tooltip label={tooltip}>
      <button
        type="button"
        data-tool-entry={tool.id}
        onClick={onClick}
        aria-label={ariaLabel}
        className={cn(
          "flex items-center justify-center gap-1.5 h-8 rounded-md whitespace-nowrap shrink-0 duration-fast ease-spring active:scale-[0.97]",
          "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/30",
          PRESS_TRANSITION,
          totalTokens > 0 ? "px-2 sm:px-2.5" : "w-8",
          active
            ? "bg-subtle text-ink-primary"
            : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
        )}
      >
        <Icon className={cn("h-3.5 w-3.5 shrink-0", utilColor)} strokeWidth={1.5} />
        {usageLabel && (
          <>
            <span className="hidden 2xl:inline font-mono text-[11px] tabular-nums text-ink-primary">{usageLabel}</span>
            <span className="hidden sm:inline 2xl:hidden font-mono text-[11px] tabular-nums text-ink-primary">{compactLabel}</span>
          </>
        )}
      </button>
    </Tooltip>
  );
}

/** The task drawer's single entry, with the live count of running background tasks. */
export function TasksButton({ tool, active, onClick }: TopNavButtonProps) {
  return <BackgroundTasksPill toolEntry={tool.id} onClick={onClick} active={active} />;
}

/** The Settings drawer's entry; its tooltip names the registry shortcut. */
export function SettingsButton({ tool, active, onClick, tooltipSide }: TopNavButtonProps) {
  const { t } = useI18n();
  const shortcut = tool.shortcut ? formatShortcut(tool.shortcut.mac, tool.shortcut.other) : null;
  const Icon = tool.icon;
  return (
    <Tooltip label={shortcut ? `${t(tool.labelKey)} (${shortcut})` : t(tool.labelKey)} align="end" side={tooltipSide}>
      <Button
        variant="ghost"
        size="icon"
        data-tool-entry={tool.id}
        onClick={onClick}
        className={cn("text-ink-sidebar", active && "text-ink-sidebar-active bg-sidebar-active")}
        aria-label={t("nav.toggleSettingsAria")}
      >
        <Icon className="h-4 w-4" strokeWidth={1.5} />
      </Button>
    </Tooltip>
  );
}

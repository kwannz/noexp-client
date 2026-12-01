import type { PointerEventHandler, ReactNode } from "react";
import { ArrowLeftRight } from "lucide-react";
import { useI18n } from "@/core/i18n";
import { Button, Tooltip } from "@/ui/primitives";
import { cn, formatShortcut } from "@/ui/utils";

interface WorkspacePanelHeaderProps {
  children: ReactNode;
  actions?: ReactNode;
  canSwap: boolean;
  onSwap?: () => void;
  onPointerDown?: PointerEventHandler<HTMLDivElement>;
  swapTestId: string;
  compact?: boolean;
}

export function WorkspacePanelHeader({
  children,
  actions,
  canSwap,
  onSwap,
  onPointerDown,
  swapTestId,
  compact = false,
}: WorkspacePanelHeaderProps) {
  const { t } = useI18n();
  return (
    <div
      onPointerDown={canSwap ? onPointerDown : undefined}
      title={canSwap ? t("layout.dragHeaderHint") : undefined}
      className={cn(
        "shrink-0 px-3 flex items-center justify-between border-b border-hairline gap-2 select-none",
        compact ? "h-[34px] bg-surface/60" : "h-[46px]",
        canSwap && "cursor-grab active:cursor-grabbing",
      )}
    >
      <div className="min-w-0 overflow-x-auto">{children}</div>
      <div className="flex items-center gap-1 shrink-0">
        {canSwap && onSwap && (
          <Tooltip
            label={t("layout.swapSidesTooltip", {
              shortcut: formatShortcut("⌘⇧\\", "Ctrl+Shift+\\"),
            })}
            align="end"
          >
            <Button
              variant="ghost"
              size="icon"
              className={compact ? "h-6 w-6" : undefined}
              data-testid={swapTestId}
              onClick={onSwap}
              aria-label={t("layout.swapSides")}
            >
              <ArrowLeftRight className="h-3.5 w-3.5" />
            </Button>
          </Tooltip>
        )}
        {actions}
      </div>
    </div>
  );
}

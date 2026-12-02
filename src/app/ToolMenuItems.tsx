import { Check } from "lucide-react";
import { useI18n } from "@/core/i18n";
import { useLayoutStore } from "@/core/layoutStore";
import { cn } from "@/ui/utils";
import { toggleDrawerTool, toolsWithEntry } from "@/app/toolRegistry";

export type TopNavMenu = "tools" | "system";

const MENU_ENTRY = { tools: "tools-menu", system: "system-menu" } as const;

/** The tools of one TopNav menu, as the tool registry lists them (UI-04). */
export function menuTools(menu: TopNavMenu) {
  return toolsWithEntry(MENU_ENTRY[menu]);
}

/**
 * The items of a TopNav menu, generated from the tool registry. Picking one closes the menu
 * (`onPick` returns focus to its trigger) and opens or closes that tool.
 */
export function ToolMenuItems({ menu, onPick }: { menu: TopNavMenu; onPick: () => void }) {
  const { t } = useI18n();
  const activeDrawer = useLayoutStore((s) => s.activeDrawer);
  return (
    <>
      {menuTools(menu).map((tool) => {
        const Icon = tool.icon;
        const active = activeDrawer === tool.id;
        return (
          <button
            key={tool.id}
            type="button"
            role="menuitem"
            data-tool-entry={tool.id}
            onClick={() => {
              onPick();
              toggleDrawerTool(tool.id);
            }}
            className={cn(
              "w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-[5px] text-[12px] transition-colors",
              active
                ? "bg-elevated text-ink-primary font-medium"
                : "text-ink-secondary hover:bg-subtle hover:text-ink-primary",
            )}
          >
            <span className="flex items-center gap-2 min-w-0">
              <Icon className="h-3.5 w-3.5 text-ink-muted shrink-0" strokeWidth={1.5} />
              <span className="truncate">{t(tool.labelKey)}</span>
            </span>
            {active && <Check className="h-3 w-3 text-accent-warm shrink-0" />}
          </button>
        );
      })}
    </>
  );
}

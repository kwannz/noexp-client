/**
 * 职责：侧栏折叠时保留 50px 图标导航、展开和新建对话入口。
 * 边界与依赖：仅消费现有工具注册表与布局状态，不另建功能入口清单。
 * 核心不变量：只在桌面折叠态挂载，与展开侧栏互斥；每个图标具有三语可访问名称。
 */
import { PanelLeft, Plus } from "lucide-react";
import { useI18n } from "@/core/i18n";
import { useLayoutStore } from "@/core/layoutStore";
import { Button, Tooltip } from "@/ui/primitives";
import { cn } from "@/ui/utils";
import { SIDEBAR_FOOTER_TOOLS, toggleTool, toolsWithEntry } from "./toolRegistry";

export function SidebarRail({ onExpand, onNewChat }: { onExpand: () => void; onNewChat: () => void }) {
  const { t } = useI18n();
  const active = useLayoutStore((state) => state.activeDrawer ?? state.activePage);
  return (
    <nav
      aria-label={t("nav.rail")}
      data-testid="sidebar-rail"
      className="flex w-[50px] min-w-[50px] shrink-0 flex-col items-center gap-2 border-x border-hairline bg-sidebar py-3"
    >
      <Tooltip label={t("nav.showSidebar")}>
        <Button size="icon" variant="ghost" onClick={onExpand} aria-label={t("nav.showSidebar")}>
          <PanelLeft className="h-4 w-4" />
        </Button>
      </Tooltip>
      <Tooltip label={t("sidebar.newChat")}>
        <Button size="icon" variant="ghost" onClick={onNewChat} aria-label={t("sidebar.newChat")}>
          <Plus className="h-4 w-4" />
        </Button>
      </Tooltip>
      <div className="mt-2 flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto">
        {[...toolsWithEntry("sidebar"), ...toolsWithEntry("sidebar-more")].map((tool) => (
          <Tooltip key={tool.id} label={t(tool.labelKey)}>
            <Button
              size="icon"
              variant="ghost"
              data-tool-entry={tool.id}
              aria-label={t(tool.labelKey)}
              aria-pressed={active === tool.id}
              onClick={() => toggleTool(tool.id)}
              className={cn(
                "text-ink-sidebar",
                active === tool.id && "bg-sidebar-active text-ink-sidebar-active",
              )}
            >
              <tool.icon className="h-4 w-4" strokeWidth={1.6} />
            </Button>
          </Tooltip>
        ))}
      </div>
      {SIDEBAR_FOOTER_TOOLS.map((tool) => (
        <tool.button
          key={tool.id}
          tool={tool}
          active={active === tool.id}
          tooltipSide="top"
          onClick={() => toggleTool(tool.id)}
        />
      ))}
    </nav>
  );
}

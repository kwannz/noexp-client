import type { PointerEvent as ReactPointerEvent, ReactNode, RefObject } from "react";
import { MAX_REGION_PCT, MIN_CHAT_WIDTH_PX, type PanelKind, type RegionId, type WorkspaceLayout } from "@/core/layoutModel";
import { useI18n } from "@/core/i18n";
import { SegmentedControl } from "@/ui/primitives";
import { cn } from "@/ui/utils";

interface DualRegionContainerProps {
  layout: WorkspaceLayout;
  splitOpen: boolean;
  isCompactViewport: boolean;
  narrowActivePane: PanelKind;
  onNarrowPaneChange: (pane: PanelKind) => void;
  showPaneSwitcher: boolean;
  regionsContainerRef: RefObject<HTMLDivElement>;
  isDraggingSplit: boolean;
  dragSwapTargetRegion: RegionId | null;
  onStartSplitDrag: (e: ReactPointerEvent<HTMLDivElement>) => void;
  onResetSplitWidth: () => void;
  chatPane: ReactNode;
  workspacePane: ReactNode;
  sidePane: ReactNode;
  openSideAction: ReactNode;
}

export function DualRegionContainer({
  layout, splitOpen, isCompactViewport: compact, narrowActivePane: pane, onNarrowPaneChange,
  showPaneSwitcher, regionsContainerRef, isDraggingSplit, dragSwapTargetRegion,
  onStartSplitDrag, onResetSplitWidth, chatPane, workspacePane, sidePane, openSideAction,
}: DualRegionContainerProps) {
  const { t } = useI18n();
  const hasDock = splitOpen || Boolean(sidePane);
  const chatVisible = !compact || pane === "chat";
  const toolsVisible = splitOpen && (!compact || pane === "workspace");
  const sideVisible = !!sidePane && (!compact || pane === "side");
  const dockVisible = toolsVisible || sideVisible;
  const minChatWidth = `min(${MIN_CHAT_WIDTH_PX}px, ${MAX_REGION_PCT}%)`;
  function regionStyle(region: RegionId) {
    const width = layout.regions[region === "a" ? 0 : 1].width;
    return compact || !hasDock ? { flex: "1 1 0%" } : {
      order: region === "a" ? 0 : 2, flex: `${width} 1 0%`,
      minWidth: region === layout.placement.chat ? minChatWidth : undefined,
    };
  }
  const regionClass = (region: RegionId) => cn("h-full min-w-0 overflow-hidden relative",
    dragSwapTargetRegion === region && "ring-2 ring-inset ring-accent-warm/70");

  return <div className="flex-1 min-w-0 h-full flex flex-col overflow-hidden">
    {compact && showPaneSwitcher && <div data-testid="narrow-pane-switcher"
        className="h-10 shrink-0 px-3 flex items-center justify-center border-b border-hairline bg-surface">
      <SegmentedControl size="xs" value={pane} onChange={onNarrowPaneChange}
        options={[{ value: "chat", label: t("side.main") }, { value: "workspace", label: t("nav.toolsMenu") },
          { value: "side", label: t("side.title") }]} />
    </div>}
    <div ref={regionsContainerRef} className="flex flex-1 min-w-0 min-h-0 overflow-hidden relative">
      <div data-region={layout.placement.chat} data-workspace-region="main"
        style={regionStyle(layout.placement.chat)}
        className={cn(regionClass(layout.placement.chat), chatVisible ? "flex" : "hidden")}>
        {chatPane}
      </div>
      {!compact && hasDock && <div role="separator" aria-orientation="vertical"
        aria-label={t("layout.resizeSplitAria")} title={t("layout.resizeSplitHint")}
        onPointerDown={onStartSplitDrag} onDoubleClick={onResetSplitWidth} style={{ order: 1 }}
        className="group relative w-[6px] -mx-[3px] z-20 cursor-col-resize flex items-center justify-center shrink-0 select-none">
        <span className={cn("h-full w-px", isDraggingSplit ? "bg-accent-warm" : "bg-transparent group-hover:bg-accent-warm/70")} />
      </div>}
      <div data-region={layout.placement.workspace} data-workspace-region="dock"
        style={regionStyle(layout.placement.workspace)}
        className={cn(regionClass(layout.placement.workspace), dockVisible ? "flex flex-col" : "hidden")}>
        {hasDock && <div data-workspace-region="tools"
          className={cn("min-h-0 min-w-0 w-full flex-1", toolsVisible ? "flex" : "hidden")}>{workspacePane}</div>}
        {sidePane && <div data-workspace-region="side"
          className={cn("min-h-0 min-w-0 w-full flex-1 overflow-hidden border-t border-hairline", sideVisible ? "flex" : "hidden")}>{sidePane}</div>}
        {!compact && splitOpen && !sidePane && openSideAction}
      </div>
    </div>
  </div>;
}

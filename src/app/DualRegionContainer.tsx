import type { PointerEvent as ReactPointerEvent, ReactNode, RefObject } from "react";
import type { PanelKind, RegionId, WorkspaceLayout } from "@/core/layoutModel";
import { MAX_REGION_PCT, MIN_CHAT_WIDTH_PX } from "@/core/layoutModel";
import { useI18n } from "@/core/i18n";
import { SegmentedControl } from "@/ui/primitives";
import { cn } from "@/ui/utils";

interface DualRegionContainerProps {
  layout: WorkspaceLayout;
  splitOpen: boolean;
  isCompactViewport: boolean;
  narrowActivePane: PanelKind;
  onNarrowPaneChange: (pane: PanelKind) => void;
  regionsContainerRef: RefObject<HTMLDivElement>;
  isDraggingSplit: boolean;
  dragSwapTargetRegion: RegionId | null;
  onStartSplitDrag: (e: ReactPointerEvent<HTMLDivElement>) => void;
  onResetSplitWidth: () => void;
  chatPane: ReactNode;
  workspacePane: ReactNode;
  sideChat?: boolean;
}

export function DualRegionContainer({
  layout,
  splitOpen,
  isCompactViewport,
  narrowActivePane,
  onNarrowPaneChange,
  regionsContainerRef,
  isDraggingSplit,
  dragSwapTargetRegion,
  onStartSplitDrag,
  onResetSplitWidth,
  chatPane,
  workspacePane,
  sideChat = false,
}: DualRegionContainerProps) {
  const { t } = useI18n();

  if (isCompactViewport) {
    return (
      <div className="flex-1 min-w-0 h-full flex flex-col overflow-hidden">
        {splitOpen && (
          <div
            data-testid="narrow-pane-switcher"
            className="h-10 shrink-0 px-3 flex items-center justify-center border-b border-hairline bg-surface"
          >
            <SegmentedControl
              size="xs"
              value={narrowActivePane}
              onChange={onNarrowPaneChange}
              options={[
                { value: "chat", label: t(sideChat ? "side.main" : "layout.chatPaneTitle") },
                { value: "workspace", label: t(sideChat ? "side.title" : "layout.workspacePaneTitle") },
              ]}
            />
          </div>
        )}
        <div className="flex-1 min-h-0 flex overflow-hidden">
          {splitOpen && narrowActivePane === "workspace"
            ? workspacePane
            : chatPane}
        </div>
      </div>
    );
  }

  if (!splitOpen) {
    return (
      <div
        ref={regionsContainerRef}
        className="flex-1 min-w-0 h-full flex overflow-hidden"
      >
        {chatPane}
      </div>
    );
  }

  const regionA = layout.regions[0];
  const regionB = layout.regions[1];
  const panelFor = (id: RegionId) =>
    layout.placement.chat === id ? chatPane : workspacePane;
  const minChatWidth = `min(${MIN_CHAT_WIDTH_PX}px, ${MAX_REGION_PCT}%)`;

  return (
    <div
      ref={regionsContainerRef}
      className="flex-1 min-w-0 h-full flex overflow-hidden relative"
    >
      <div
        data-region="a"
        style={{ flex: `${regionA.width} 1 0%`, minWidth: layout.placement.chat === regionA.id ? minChatWidth : undefined, contain: "layout style" }}
        className={cn(
          "min-w-0 h-full flex overflow-hidden relative",
          dragSwapTargetRegion === "a" &&
            "ring-2 ring-inset ring-accent-warm/70",
        )}
      >
        {panelFor("a")}
      </div>

      <div
        role="separator"
        aria-orientation="vertical"
        aria-label={t("layout.resizeSplitAria")}
        title={t("layout.resizeSplitHint")}
        onPointerDown={onStartSplitDrag}
        onDoubleClick={onResetSplitWidth}
        className="group relative w-[6px] -mx-[3px] z-20 cursor-col-resize flex items-center justify-center shrink-0 select-none"
      >
        <span
          className={cn(
            "h-full w-px transition-colors duration-[var(--dur-fast)]",
            isDraggingSplit
              ? "bg-accent-warm w-[2px]"
              : "bg-transparent group-hover:bg-accent-warm/70",
          )}
        />
      </div>

      <div
        data-region="b"
        style={{ flex: `${regionB.width} 1 0%`, minWidth: layout.placement.chat === regionB.id ? minChatWidth : undefined, contain: "layout style" }}
        className={cn(
          "min-w-0 h-full flex overflow-hidden relative",
          dragSwapTargetRegion === "b" &&
            "ring-2 ring-inset ring-accent-warm/70",
        )}
      >
        {panelFor("b")}
      </div>
    </div>
  );
}

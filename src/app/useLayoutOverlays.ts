/**
 * 职责：双区域工作区指针拖拽缩放、面板顶栏跨中线互换与布局覆盖层状态聚合。
 * 边界与依赖：归属 `src/app/`，连接 `@/core/layoutModel` 纯几何计算与 `@/core/layoutStore`。
 * 核心不变量/约束：拖拽松手时才持久化宽度；窄屏视口打开侧栏时自动收起浮层；零 `as` 断言。
 */
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type PointerEvent as ReactPointerEvent,
  type SetStateAction,
} from "react";
import { canSwapPanels, resizeRegionsFromPointer, shouldSwapOnHeaderDrop, type RegionId } from "@/core/layoutModel";
import { useLayoutStore } from "@/core/layoutStore";

function bindWindowDrag(onMove: (ev: PointerEvent) => void, onEnd: (ev: PointerEvent) => void): void {
  const finish = (ev: PointerEvent) => {
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", finish);
    window.removeEventListener("pointercancel", finish);
    onEnd(ev);
  };
  window.addEventListener("pointermove", onMove);
  window.addEventListener("pointerup", finish);
  window.addEventListener("pointercancel", finish);
}

export function useLayoutOverlays() {
  const s = useLayoutStore();
  const [isDraggingSplit, setIsDraggingSplit] = useState(false);
  const [dragSwapTargetRegion, setDragSwapTargetRegion] = useState<RegionId | null>(null);
  const regionsContainerRef = useRef<HTMLDivElement>(null);

  const isCompactViewport = s.viewportTier === "narrow";
  const sidebarOpen = s.layout.sidebar.open;
  const sidebarSide = s.layout.sidebar.side;

  const setSidebarOpen: Dispatch<SetStateAction<boolean>> = useCallback((next) => {
    const prev = useLayoutStore.getState().layout.sidebar.open;
    s.setSidebarOpen(typeof next === "function" ? next(prev) : next);
  }, [s.setSidebarOpen]);

  const toggleSidebar = useCallback(() => {
    const next = !useLayoutStore.getState().layout.sidebar.open;
    if (next && isCompactViewport) s.closeAllOverlays();
    s.setSidebarOpen(next);
  }, [isCompactViewport, s.closeAllOverlays, s.setSidebarOpen]);

  useEffect(() => {
    if (typeof window === "undefined") return;
    const onResize = () => s.setViewportWidth(window.innerWidth);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [s.setViewportWidth]);

  const startSplitDrag = (e: ReactPointerEvent<HTMLDivElement>) => {
    const container = !isCompactViewport ? regionsContainerRef.current : null;
    if (!container) return;
    e.preventDefault();
    const rect = container.getBoundingClientRect();
    setIsDraggingSplit(true);
    const prevCursor = document.body.style.cursor;
    const prevSelect = document.body.style.userSelect;
    document.body.style.cursor = "col-resize";
    document.body.style.userSelect = "none";

    const applyResize = (clientX: number, persist: boolean) => {
      const resized = resizeRegionsFromPointer(useLayoutStore.getState().layout, rect.left, rect.width, clientX);
      s.setRegionWidths(resized.regions[0].width, resized.regions[1].width, persist);
    };
    bindWindowDrag(
      (ev) => applyResize(ev.clientX, false),
      (ev) => {
        document.body.style.cursor = prevCursor;
        document.body.style.userSelect = prevSelect;
        setIsDraggingSplit(false);
        applyResize(ev.clientX, true);
      },
    );
  };

  const startPanelHeaderDrag = (panelRegion: RegionId, e: ReactPointerEvent<HTMLElement>) => {
    if (!canSwapPanels(s.viewportTier)) return;
    if (e.target instanceof Element && e.target.closest("button, input, a, [role='button']")) return;
    const container = regionsContainerRef.current;
    if (!container) return;
    const startX = e.clientX;
    const rect = container.getBoundingClientRect();
    let dragging = false;

    bindWindowDrag(
      (ev) => {
        if (!dragging && Math.abs(ev.clientX - startX) < 12) return;
        dragging = true;
        const willSwap = shouldSwapOnHeaderDrop(panelRegion, rect.left, rect.width, ev.clientX);
        setDragSwapTargetRegion(willSwap ? (panelRegion === "a" ? "b" : "a") : null);
      },
      (ev) => {
        setDragSwapTargetRegion(null);
        if (dragging && shouldSwapOnHeaderDrop(panelRegion, rect.left, rect.width, ev.clientX)) s.swapPanels();
      },
    );
  };

  return {
    viewportTier: s.viewportTier,
    layout: s.layout,
    narrowActivePane: s.narrowActivePane,
    setNarrowActivePane: s.setNarrowActivePane,
    regionsContainerRef,
    isCompactViewport,
    sidebarOpen,
    sidebarSide,
    setSidebarOpen,
    flipSidebarSide: s.flipSidebarSide,
    swapPanels: s.swapPanels,
    resetLayout: s.resetLayout,
    splitOpen: s.splitOpen,
    setSplitOpen: s.setSplitOpen,
    splitTab: s.splitTab,
    setSplitTab: s.setSplitTab,
    isDraggingSplit,
    dragSwapTargetRegion,
    startSplitDrag,
    startPanelHeaderDrag,
    resetSplitWidth: s.resetLayout,
    activeDrawer: s.activeDrawer,
    modelPaletteOpen: s.modelPaletteOpen,
    setModelPaletteOpen: s.setModelPaletteOpen,
    anyDrawerOpen: s.activeDrawer !== null,
    closeAllOverlays: s.closeAllOverlays,
    toggleModelPalette: s.toggleModelPalette,
    toggleSidebar,
  };
}

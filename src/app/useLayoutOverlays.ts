import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type PointerEvent as ReactPointerEvent,
  type SetStateAction,
} from "react";
import {
  canSwapPanels,
  resizeRegionsFromPointer,
  shouldSwapOnHeaderDrop,
  type RegionId,
} from "@/core/layoutModel";
import { useLayoutStore } from "@/core/layoutStore";

/** Layout state and pointer handling for the regions; tools open through the tool registry. */
export function useLayoutOverlays() {
  const splitOpen = useLayoutStore((s) => s.splitOpen);
  const setSplitOpen = useLayoutStore((s) => s.setSplitOpen);
  const splitTab = useLayoutStore((s) => s.splitTab);
  const setSplitTab = useLayoutStore((s) => s.setSplitTab);
  const [isDraggingSplit, setIsDraggingSplit] = useState(false);
  const [dragSwapTargetRegion, setDragSwapTargetRegion] =
    useState<RegionId | null>(null);
  const regionsContainerRef = useRef<HTMLDivElement | null>(null);

  const viewportTier = useLayoutStore((s) => s.viewportTier);
  const layout = useLayoutStore((s) => s.layout);
  const narrowActivePane = useLayoutStore((s) => s.narrowActivePane);
  const setViewportWidth = useLayoutStore((s) => s.setViewportWidth);
  const setLayoutSidebarOpen = useLayoutStore((s) => s.setSidebarOpen);
  const setRegionWidths = useLayoutStore((s) => s.setRegionWidths);
  const swapPanels = useLayoutStore((s) => s.swapPanels);
  const flipSidebarSide = useLayoutStore((s) => s.flipSidebarSide);
  const resetLayout = useLayoutStore((s) => s.resetLayout);
  const setNarrowActivePane = useLayoutStore((s) => s.setNarrowActivePane);

  const activeDrawer = useLayoutStore((s) => s.activeDrawer);
  const modelPaletteOpen = useLayoutStore((s) => s.modelPaletteOpen);
  const setModelPaletteOpen = useLayoutStore((s) => s.setModelPaletteOpen);
  const toggleModelPalette = useLayoutStore((s) => s.toggleModelPalette);
  const closeAllOverlays = useLayoutStore((s) => s.closeAllOverlays);

  const isCompactViewport = viewportTier === "narrow";
  const sidebarOpen = layout.sidebar.open;
  const sidebarSide = layout.sidebar.side;

  const setSidebarOpen: Dispatch<SetStateAction<boolean>> = useCallback(
    (next) => {
      const prev = useLayoutStore.getState().layout.sidebar.open;
      const resolved = typeof next === "function" ? next(prev) : next;
      setLayoutSidebarOpen(resolved);
    },
    [setLayoutSidebarOpen],
  );

  const toggleSidebar = useCallback(() => {
    const prev = useLayoutStore.getState().layout.sidebar.open;
    const next = !prev;
    if (next && isCompactViewport) {
      closeAllOverlays();
    }
    setLayoutSidebarOpen(next);
  }, [closeAllOverlays, isCompactViewport, setLayoutSidebarOpen]);

  useEffect(() => {
    if (typeof window === "undefined") return;
    const onResize = () => setViewportWidth(window.innerWidth);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [setViewportWidth]);

  // Smooth resizer adjusting `regions[0].width` & `regions[1].width` regardless of placement.
  const startSplitDrag = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (isCompactViewport) return;
    const container = regionsContainerRef.current;
    if (!container) return;
    e.preventDefault();
    const rect = container.getBoundingClientRect();
    setIsDraggingSplit(true);
    const prevCursor = document.body.style.cursor;
    const prevSelect = document.body.style.userSelect;
    document.body.style.cursor = "col-resize";
    document.body.style.userSelect = "none";

    const onMove = (ev: PointerEvent) => {
      const current = useLayoutStore.getState().layout;
      const resized = resizeRegionsFromPointer(
        current,
        rect.left,
        rect.width,
        ev.clientX,
      );
      setRegionWidths(resized.regions[0].width, resized.regions[1].width, false);
    };

    const onUp = (ev: PointerEvent) => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      document.body.style.cursor = prevCursor;
      document.body.style.userSelect = prevSelect;
      setIsDraggingSplit(false);
      const current = useLayoutStore.getState().layout;
      const resized = resizeRegionsFromPointer(
        current,
        rect.left,
        rect.width,
        ev.clientX,
      );
      setRegionWidths(resized.regions[0].width, resized.regions[1].width, true);
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  };

  // M17 Entry #2: Drag panel header across horizontal midline to swap panels.
  const startPanelHeaderDrag = (
    panelRegion: RegionId,
    e: ReactPointerEvent<HTMLElement>,
  ) => {
    if (!canSwapPanels(viewportTier)) return;
    // Ignore clicks on buttons/inputs inside the header
    if ((e.target as HTMLElement | null)?.closest("button, input, a, [role='button']")) {
      return;
    }
    const container = regionsContainerRef.current;
    if (!container) return;
    const startX = e.clientX;
    const rect = container.getBoundingClientRect();
    let dragging = false;

    const onMove = (ev: PointerEvent) => {
      if (!dragging && Math.abs(ev.clientX - startX) < 12) return;
      dragging = true;
      const willSwap = shouldSwapOnHeaderDrop(
        panelRegion,
        rect.left,
        rect.width,
        ev.clientX,
      );
      setDragSwapTargetRegion(
        willSwap ? (panelRegion === "a" ? "b" : "a") : null,
      );
    };

    const onUp = (ev: PointerEvent) => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      setDragSwapTargetRegion(null);
      if (
        dragging &&
        shouldSwapOnHeaderDrop(panelRegion, rect.left, rect.width, ev.clientX)
      ) {
        swapPanels();
      }
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  };

  const resetSplitWidth = () => {
    resetLayout();
  };

  const anyDrawerOpen = activeDrawer !== null;

  return {
    viewportTier,
    layout,
    narrowActivePane,
    setNarrowActivePane,
    regionsContainerRef,
    isCompactViewport,
    sidebarOpen,
    sidebarSide,
    setSidebarOpen,
    flipSidebarSide,
    swapPanels,
    resetLayout,
    splitOpen,
    setSplitOpen,
    splitTab,
    setSplitTab,
    isDraggingSplit,
    dragSwapTargetRegion,
    startSplitDrag,
    startPanelHeaderDrag,
    resetSplitWidth,
    activeDrawer,
    modelPaletteOpen,
    setModelPaletteOpen,
    anyDrawerOpen,
    closeAllOverlays,
    toggleModelPalette,
    toggleSidebar,
  };
}

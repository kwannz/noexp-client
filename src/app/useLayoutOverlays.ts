import type { SplitPaneTab } from "@/core/layoutModel";
import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type PointerEvent as ReactPointerEvent,
  type RefObject,
  type SetStateAction,
} from "react";
import {
  canSwapPanels,
  resizeRegionsFromPointer,
  shouldSwapOnHeaderDrop,
  type RegionId,
} from "@/core/layoutModel";
import { useLayoutStore, type DrawerId } from "@/core/layoutStore";
import { getActiveRunIdForConversation } from "@/core/runStore";
import { useChatStore } from "@/features/chat/store";
import { useDiagnosticsStore } from "@/features/diagnostics/store";

export interface UseLayoutOverlaysOptions {
  activeConvIdRef: RefObject<string | null>;
  sideVisible: RefObject<boolean>;
}

export function useLayoutOverlays({ activeConvIdRef, sideVisible }: UseLayoutOverlaysOptions) {
  const [splitOpen, setSplitOpenState] = useState(false);
  const [splitTab, setSplitTab] = useState<SplitPaneTab>(
    "browser",
  );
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
  const openDrawer = useLayoutStore((s) => s.openDrawer);
  const closeDrawer = useLayoutStore((s) => s.closeDrawer);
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

  const setSplitOpen: Dispatch<SetStateAction<boolean>> = useCallback(
    (next) => {
      setSplitOpenState((prev) => {
        const resolved = typeof next === "function" ? next(prev) : next;
        if (useLayoutStore.getState().viewportTier === "narrow") {
          setNarrowActivePane(resolved ? "workspace" : "chat");
        }
        return resolved;
      });
    },
    [setNarrowActivePane],
  );

  const collapseCompactChrome = useCallback(() => {
    if (isCompactViewport) {
      setSidebarOpen(false);
      setSplitOpen(false);
    }
  }, [isCompactViewport, setSidebarOpen, setSplitOpen]);

  const handleCloseDrawer = useCallback(() => {
    if (useLayoutStore.getState().activeDrawer === "settings") {
      useChatStore.getState().clearPendingGatewaySends();
    }
    closeDrawer();
  }, [closeDrawer]);

  const openDrawerExclusive = useCallback(
    (id: DrawerId) => {
      collapseCompactChrome();
      openDrawer(id);
    },
    [collapseCompactChrome, openDrawer],
  );

  const toggleDrawerExclusive = useCallback(
    (id: DrawerId) => {
      if (useLayoutStore.getState().activeDrawer === id) {
        handleCloseDrawer();
        return;
      }
      collapseCompactChrome();
      openDrawer(id);
    },
    [collapseCompactChrome, handleCloseDrawer, openDrawer],
  );

  const openDiagnosticsForRun = useCallback(
    (runId?: string | null, conversationId?: string | null) => {
      collapseCompactChrome();
      useLayoutStore.getState().openDiagnosticsTab("trace");
      void useDiagnosticsStore.getState().loadForRun(runId, conversationId);
    },
    [collapseCompactChrome],
  );

  const toggleDiagnosticsDrawer = useCallback(() => {
    if (useLayoutStore.getState().activeDrawer === "diagnostics") {
      handleCloseDrawer();
      return;
    }
    const activeRunId = getActiveRunIdForConversation(activeConvIdRef.current);
    openDiagnosticsForRun(activeRunId);
  }, [activeConvIdRef, handleCloseDrawer, openDiagnosticsForRun]);

  const toggleSidebar = useCallback(() => {
    const prev = useLayoutStore.getState().layout.sidebar.open;
    const next = !prev;
    if (next && isCompactViewport) {
      setSplitOpen(false);
      closeAllOverlays();
    }
    setLayoutSidebarOpen(next);
  }, [closeAllOverlays, isCompactViewport, setLayoutSidebarOpen, setSplitOpen]);

  useEffect(() => {
    if (typeof window === "undefined") return;
    const onResize = () => {
      const prevCompact = useLayoutStore.getState().viewportTier === "narrow";
      setViewportWidth(window.innerWidth);
      const nowCompact = useLayoutStore.getState().viewportTier === "narrow";
      if (!prevCompact && nowCompact) {
        if (sideVisible.current) setNarrowActivePane("workspace");
        else setSplitOpenState(false);
      }
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [setNarrowActivePane, setViewportWidth, sideVisible]);

  // Smooth resizer adjusting `regions[0].width` & `regions[1].width` regardless of placement.
  const startSplitDrag = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (isCompactViewport || !splitOpen) return;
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
    if (!canSwapPanels(viewportTier) || !splitOpen) return;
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
    handleCloseDrawer,
    openDrawerExclusive,
    toggleDrawerExclusive,
    openDiagnosticsForRun,
    toggleDiagnosticsDrawer,
    toggleModelPalette,
    toggleSidebar,
  };
}

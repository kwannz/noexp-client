import { useCallback, useEffect, useState, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import { useLayoutStore, type DrawerId } from "@/core/layoutStore";
import { getActiveRunIdForConversation } from "@/core/runStore";
import { useChatStore } from "@/features/chat/store";
import { useDiagnosticsStore } from "@/features/diagnostics/store";
import { useFeedbackStore } from "@/features/feedback/store";

const SPLIT_WIDTH_KEY = "noexp-split-width";
const LEGACY_SPLIT_WIDTH_KEY = "prism-split-width";

function getDefaultSplitWidth(): number {
  if (typeof window === "undefined") return 480;
  return Math.round(Math.min(640, Math.max(380, window.innerWidth * 0.44)));
}

function clampSplitWidth(px: number): number {
  if (typeof window === "undefined") return Math.min(720, Math.max(320, px));
  const maxAllowed = Math.min(720, Math.round(window.innerWidth * 0.62));
  return Math.round(Math.min(maxAllowed, Math.max(320, px)));
}

function readStoredSplitWidth(): number {
  try {
    let raw = localStorage.getItem(SPLIT_WIDTH_KEY);
    if (!raw) {
      const legacy = localStorage.getItem(LEGACY_SPLIT_WIDTH_KEY);
      if (legacy) {
        localStorage.setItem(SPLIT_WIDTH_KEY, legacy);
        raw = legacy;
      }
    }
    if (raw) {
      const parsed = Number(raw);
      if (Number.isFinite(parsed) && parsed >= 300) {
        return clampSplitWidth(parsed);
      }
    }
  } catch (err) {
    console.warn("[noexp/layout] failed to read stored split width:", err);
  }
  return getDefaultSplitWidth();
}

export interface UseLayoutOverlaysOptions {
  activeConvIdRef: RefObject<string | null>;
}

export function useLayoutOverlays({ activeConvIdRef }: UseLayoutOverlaysOptions) {
  const [isCompactViewport, setIsCompactViewport] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.innerWidth < 1024 : false,
  );
  const [sidebarOpen, setSidebarOpen] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.innerWidth >= 1024 : true,
  );
  const [splitOpen, setSplitOpen] = useState(false);
  const [splitTab, setSplitTab] = useState<"browser" | "preview" | "terminal">(
    "browser",
  );
  const [splitWidth, setSplitWidth] = useState<number>(() =>
    readStoredSplitWidth(),
  );
  const [isDraggingSplit, setIsDraggingSplit] = useState(false);

  const activeDrawer = useLayoutStore((s) => s.activeDrawer);
  const modelPaletteOpen = useLayoutStore((s) => s.modelPaletteOpen);
  const openDrawer = useLayoutStore((s) => s.openDrawer);
  const closeDrawer = useLayoutStore((s) => s.closeDrawer);
  const setModelPaletteOpen = useLayoutStore((s) => s.setModelPaletteOpen);
  const toggleModelPalette = useLayoutStore((s) => s.toggleModelPalette);
  const closeAllOverlays = useLayoutStore((s) => s.closeAllOverlays);

  const collapseCompactChrome = useCallback(() => {
    if (isCompactViewport) {
      setSidebarOpen(false);
      setSplitOpen(false);
    }
  }, [isCompactViewport]);

  const handleCloseDrawer = useCallback(() => {
    if (useLayoutStore.getState().activeDrawer === "settings") {
      useChatStore.getState().clearPendingGatewaySend();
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
    (runId?: string | null) => {
      collapseCompactChrome();
      openDrawer("diagnostics");
      void useDiagnosticsStore.getState().loadForRun(runId ?? null);
    },
    [collapseCompactChrome, openDrawer],
  );

  const toggleDiagnosticsDrawer = useCallback(() => {
    if (useLayoutStore.getState().activeDrawer === "diagnostics") {
      handleCloseDrawer();
      return;
    }
    const activeRunId = getActiveRunIdForConversation(activeConvIdRef.current);
    openDiagnosticsForRun(activeRunId);
  }, [activeConvIdRef, handleCloseDrawer, openDiagnosticsForRun]);

  const toggleFeedbackDrawer = useCallback(() => {
    if (useLayoutStore.getState().activeDrawer === "feedback") {
      handleCloseDrawer();
      return;
    }
    collapseCompactChrome();
    openDrawer("feedback");
    void useFeedbackStore.getState().prepareBlank(activeConvIdRef.current);
  }, [activeConvIdRef, collapseCompactChrome, handleCloseDrawer, openDrawer]);

  const toggleSidebar = useCallback(() => {
    setSidebarOpen((prev) => {
      const next = !prev;
      if (next && isCompactViewport) {
        setSplitOpen(false);
        closeAllOverlays();
      }
      return next;
    });
  }, [closeAllOverlays, isCompactViewport]);

  useEffect(() => {
    const onResize = () => {
      const compact = window.innerWidth < 1024;
      setIsCompactViewport((prev) => {
        if (!prev && compact) {
          setSidebarOpen(false);
          setSplitOpen(false);
        }
        return compact;
      });
      setSplitWidth((w) => clampSplitWidth(w));
    };
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);

  const startSplitDrag = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (isCompactViewport || !splitOpen) return;
    e.preventDefault();
    setIsDraggingSplit(true);
    const prevCursor = document.body.style.cursor;
    const prevSelect = document.body.style.userSelect;
    document.body.style.cursor = "col-resize";
    document.body.style.userSelect = "none";

    const onMove = (ev: PointerEvent) => {
      setSplitWidth(clampSplitWidth(window.innerWidth - ev.clientX));
    };

    const onUp = (ev: PointerEvent) => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      document.body.style.cursor = prevCursor;
      document.body.style.userSelect = prevSelect;
      setIsDraggingSplit(false);
      const finalWidth = clampSplitWidth(window.innerWidth - ev.clientX);
      setSplitWidth(finalWidth);
      try {
        localStorage.setItem(SPLIT_WIDTH_KEY, String(finalWidth));
      } catch (err) {
        console.warn("[noexp/layout] failed to persist split width:", err);
      }
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  };

  const resetSplitWidth = () => {
    const def = getDefaultSplitWidth();
    setSplitWidth(def);
    try {
      localStorage.setItem(SPLIT_WIDTH_KEY, String(def));
    } catch (err) {
      console.warn("[noexp/layout] failed to reset split width:", err);
    }
  };

  const anyDrawerOpen = activeDrawer !== null;

  return {
    isCompactViewport,
    sidebarOpen,
    setSidebarOpen,
    splitOpen,
    setSplitOpen,
    splitTab,
    setSplitTab,
    splitWidth,
    isDraggingSplit,
    startSplitDrag,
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
    toggleFeedbackDrawer,
    toggleModelPalette,
    toggleSidebar,
  };
}

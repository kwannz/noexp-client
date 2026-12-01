import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import type { SplitPaneTab } from "@/app/useCodeWorkspaceActions";

const SPLIT_WIDTH_KEY = "noexp-split-width";
const LEGACY_SPLIT_WIDTH_KEY = "prism-split-width";
const NARROW_THREE_PANE_BREAKPOINT = 1240;
const MIN_CENTER_CHAT_PX = 360;
const SIDEBAR_WIDTH_PX = 264;

export function shouldAutoCollapsePeerPane(viewportWidth: number): boolean {
  return viewportWidth < NARROW_THREE_PANE_BREAKPOINT;
}

/**
 * Returns true when an active overlay covers the docked center approval banner,
 * requiring the floating z-[70] approval banner to take over.
 */
export function isCenterApprovalCovered(
  anyDrawerOpen: boolean,
  isCompactViewport: boolean,
  splitOpen: boolean,
  sidebarOpen: boolean,
): boolean {
  return anyDrawerOpen || (isCompactViewport && (splitOpen || sidebarOpen));
}

function getDefaultSplitWidth(sidebarVisible = false): number {
  if (typeof window === "undefined") return 480;
  return clampSplitWidth(
    Math.round(window.innerWidth * 0.44),
    window.innerWidth,
    sidebarVisible,
  );
}

export function clampSplitWidth(
  px: number,
  viewportWidth: number | undefined = typeof window !== "undefined"
    ? window.innerWidth
    : undefined,
  sidebarVisible = false,
): number {
  if (viewportWidth === undefined) return Math.min(720, Math.max(320, px));
  const reserved = (sidebarVisible ? SIDEBAR_WIDTH_PX : 0) + MIN_CENTER_CHAT_PX;
  const availableForSplit = Math.max(320, viewportWidth - reserved);
  const maxAllowed = Math.min(
    720,
    Math.round(viewportWidth * 0.62),
    availableForSplit,
  );
  return Math.round(Math.min(maxAllowed, Math.max(320, px)));
}

export function computePointerSplitWidth(
  clientX: number,
  viewportWidth: number,
  sidebarOpen: boolean,
  isCompactViewport: boolean,
): number {
  return clampSplitWidth(
    viewportWidth - clientX,
    viewportWidth,
    sidebarOpen && !isCompactViewport,
  );
}

export function readStoredSplitWidth(
  sidebarVisible = typeof window !== "undefined"
    ? window.innerWidth >= 1024
    : true,
): number {
  const vw = typeof window !== "undefined" ? window.innerWidth : undefined;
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
        return clampSplitWidth(parsed, vw, sidebarVisible);
      }
    }
  } catch (err) {
    console.warn("[noexp/layout] failed to read stored split width:", err);
  }
  return getDefaultSplitWidth(sidebarVisible);
}

export interface UseLayoutOverlaysOptions {
  diagnosticsOpen: boolean;
  openDiagnosticsForRun: (runId?: string | null) => Promise<void>;
  closeDiagnostics: () => void;
  feedbackOpen: boolean;
  openFeedbackBlank: (conversationId?: string | null) => Promise<void>;
  closeFeedback: () => void;
  monitorOpen: boolean;
  openMonitorDrawer: () => Promise<void>;
  closeMonitor: () => void;
  skillsOpen: boolean;
  openSkillsDrawer: () => Promise<void>;
  closeSkills: () => void;
  schedulesOpen: boolean;
  openSchedulesDrawer: () => Promise<void>;
  closeSchedules: () => void;
  tasksOpen: boolean;
  openTasksDrawer: () => Promise<void>;
  closeTasks: () => void;
  workspaceDrawerOpen: boolean;
  setWorkspaceDrawerOpen: (open: boolean) => void;
  activeRunIdRef: RefObject<string | null>;
  activeConvIdRef: RefObject<string | null>;
}

export function useLayoutOverlays({
  diagnosticsOpen,
  openDiagnosticsForRun,
  closeDiagnostics,
  feedbackOpen,
  openFeedbackBlank,
  closeFeedback,
  monitorOpen,
  openMonitorDrawer,
  closeMonitor,
  skillsOpen,
  openSkillsDrawer,
  closeSkills,
  schedulesOpen,
  openSchedulesDrawer,
  closeSchedules,
  tasksOpen,
  openTasksDrawer,
  closeTasks,
  workspaceDrawerOpen,
  setWorkspaceDrawerOpen,
  activeRunIdRef,
  activeConvIdRef,
}: UseLayoutOverlaysOptions) {
  const [isCompactViewport, setIsCompactViewport] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.innerWidth < 1024 : false,
  );
  const [sidebarOpen, setSidebarOpen] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.innerWidth >= 1024 : true,
  );
  const sidebarOpenRef = useRef(sidebarOpen);
  sidebarOpenRef.current = sidebarOpen;
  const [splitOpen, setSplitOpen] = useState(false);
  const [splitTab, setSplitTab] = useState<SplitPaneTab>("browser");
  const [splitWidth, setSplitWidth] = useState<number>(() =>
    readStoredSplitWidth(),
  );
  const [isDraggingSplit, setIsDraggingSplit] = useState(false);

  const [modelPaletteOpen, setModelPaletteOpen] = useState(false);
  const [budgetDrawerOpen, setBudgetDrawerOpen] = useState(false);
  const [memoryDrawerOpen, setMemoryDrawerOpen] = useState(false);
  const [settingsDrawerOpen, setSettingsDrawerOpen] = useState(false);
  const [sshDrawerOpen, setSshDrawerOpen] = useState(false);
  const [rulesDrawerOpen, setRulesDrawerOpen] = useState(false);
  const [rolesDrawerOpen, setRolesDrawerOpen] = useState(false);
  const [pluginsDrawerOpen, setPluginsDrawerOpen] = useState(false);
  const [workflowsDrawerOpen, setWorkflowsDrawerOpen] = useState(false);

  const closeAllOverlays = useCallback(() => {
    setModelPaletteOpen(false);
    setBudgetDrawerOpen(false);
    setMemoryDrawerOpen(false);
    setSshDrawerOpen(false);
    setSettingsDrawerOpen(false);
    setRulesDrawerOpen(false);
    setRolesDrawerOpen(false);
    setPluginsDrawerOpen(false);
    setWorkflowsDrawerOpen(false);
    closeDiagnostics();
    closeFeedback();
    closeMonitor();
    closeSkills();
    closeSchedules();
    closeTasks();
    setWorkspaceDrawerOpen(false);
  }, [
    closeDiagnostics,
    closeFeedback,
    closeMonitor,
    closeSchedules,
    closeSkills,
    closeTasks,
    setWorkspaceDrawerOpen,
  ]);

  const collapseCompactChrome = useCallback(() => {
    if (isCompactViewport) {
      setSidebarOpen(false);
      setSplitOpen(false);
    }
  }, [isCompactViewport]);

  const openRulesDrawer = useCallback(() => {
    closeAllOverlays();
    collapseCompactChrome();
    setRulesDrawerOpen(true);
  }, [closeAllOverlays, collapseCompactChrome]);

  const openRolesDrawer = useCallback(() => {
    closeAllOverlays();
    collapseCompactChrome();
    setRolesDrawerOpen(true);
  }, [closeAllOverlays, collapseCompactChrome]);

  const openPluginsDrawer = useCallback(() => {
    closeAllOverlays();
    collapseCompactChrome();
    setPluginsDrawerOpen(true);
  }, [closeAllOverlays, collapseCompactChrome]);

  const toggleDiagnosticsDrawer = useCallback(() => {
    if (diagnosticsOpen) {
      closeDiagnostics();
      return;
    }
    closeAllOverlays();
    collapseCompactChrome();
    void openDiagnosticsForRun(activeRunIdRef.current);
  }, [
    activeRunIdRef,
    closeAllOverlays,
    closeDiagnostics,
    collapseCompactChrome,
    diagnosticsOpen,
    openDiagnosticsForRun,
  ]);

  const toggleMonitorDrawer = useCallback(() => {
    if (monitorOpen) {
      closeMonitor();
      return;
    }
    closeAllOverlays();
    collapseCompactChrome();
    void openMonitorDrawer();
  }, [
    closeAllOverlays,
    closeMonitor,
    collapseCompactChrome,
    monitorOpen,
    openMonitorDrawer,
  ]);

  const toggleFeedbackDrawer = useCallback(() => {
    if (feedbackOpen) {
      closeFeedback();
      return;
    }
    closeAllOverlays();
    collapseCompactChrome();
    void openFeedbackBlank(activeConvIdRef.current);
  }, [
    activeConvIdRef,
    closeAllOverlays,
    closeFeedback,
    collapseCompactChrome,
    feedbackOpen,
    openFeedbackBlank,
  ]);

  const openSkillsDrawerExclusive = useCallback(() => {
    closeAllOverlays();
    collapseCompactChrome();
    void openSkillsDrawer();
  }, [closeAllOverlays, collapseCompactChrome, openSkillsDrawer]);

  const toggleSkillsDrawer = useCallback(() => {
    if (skillsOpen) {
      closeSkills();
      return;
    }
    openSkillsDrawerExclusive();
  }, [closeSkills, openSkillsDrawerExclusive, skillsOpen]);

  const toggleSchedulesDrawer = useCallback(() => {
    if (schedulesOpen) {
      closeSchedules();
      return;
    }
    closeAllOverlays();
    collapseCompactChrome();
    void openSchedulesDrawer();
  }, [
    closeAllOverlays,
    closeSchedules,
    collapseCompactChrome,
    openSchedulesDrawer,
    schedulesOpen,
  ]);

  const toggleTasksDrawer = useCallback(() => {
    if (tasksOpen) {
      closeTasks();
      return;
    }
    closeAllOverlays();
    collapseCompactChrome();
    void openTasksDrawer();
  }, [
    closeAllOverlays,
    closeTasks,
    collapseCompactChrome,
    openTasksDrawer,
    tasksOpen,
  ]);

  const makeExclusiveToggle = useCallback(
    (
      isOpen: boolean,
      setter: (next: boolean) => void,
      collapseChrome: boolean,
    ) => {
      if (isOpen) {
        setter(false);
        return;
      }
      closeAllOverlays();
      if (collapseChrome) collapseCompactChrome();
      setter(true);
    },
    [closeAllOverlays, collapseCompactChrome],
  );

  const toggleMemoryDrawer = useCallback(
    () => makeExclusiveToggle(memoryDrawerOpen, setMemoryDrawerOpen, true),
    [makeExclusiveToggle, memoryDrawerOpen],
  );
  const toggleModelPalette = useCallback(
    () => makeExclusiveToggle(modelPaletteOpen, setModelPaletteOpen, false),
    [makeExclusiveToggle, modelPaletteOpen],
  );
  const toggleBudgetDrawer = useCallback(
    () => makeExclusiveToggle(budgetDrawerOpen, setBudgetDrawerOpen, true),
    [makeExclusiveToggle, budgetDrawerOpen],
  );
  const toggleSshDrawer = useCallback(
    () => makeExclusiveToggle(sshDrawerOpen, setSshDrawerOpen, true),
    [makeExclusiveToggle, sshDrawerOpen],
  );
  const toggleSettingsDrawer = useCallback(
    () => makeExclusiveToggle(settingsDrawerOpen, setSettingsDrawerOpen, true),
    [makeExclusiveToggle, settingsDrawerOpen],
  );
  const togglePluginsDrawer = useCallback(
    () => makeExclusiveToggle(pluginsDrawerOpen, setPluginsDrawerOpen, true),
    [makeExclusiveToggle, pluginsDrawerOpen],
  );
  const toggleWorkspaceDrawer = useCallback(
    () => makeExclusiveToggle(workspaceDrawerOpen, setWorkspaceDrawerOpen, true),
    [makeExclusiveToggle, setWorkspaceDrawerOpen, workspaceDrawerOpen],
  );
  const toggleWorkflowsDrawer = useCallback(
    () => makeExclusiveToggle(workflowsDrawerOpen, setWorkflowsDrawerOpen, true),
    [makeExclusiveToggle, workflowsDrawerOpen],
  );

  const toggleSidebar = useCallback(() => {
    setSidebarOpen((prev) => {
      const next = !prev;
      const narrow =
        isCompactViewport ||
        (typeof window !== "undefined" &&
          shouldAutoCollapsePeerPane(window.innerWidth));
      if (next && narrow) {
        setSplitOpen(false);
        if (isCompactViewport) closeAllOverlays();
      }
      return next;
    });
  }, [closeAllOverlays, isCompactViewport]);

  useEffect(() => {
    if (typeof window === "undefined" || isCompactViewport || !sidebarOpen) {
      return;
    }
    setSplitWidth((w) => clampSplitWidth(w, window.innerWidth, true));
  }, [sidebarOpen, isCompactViewport]);

  useEffect(() => {
    const onResize = () => {
      const vw = window.innerWidth;
      const compact = vw < 1024;
      setIsCompactViewport((prev) => {
        if (!prev && compact) {
          setSidebarOpen(false);
          setSplitOpen(false);
        }
        return compact;
      });
      if (shouldAutoCollapsePeerPane(vw)) {
        setSplitOpen((isSplit) => {
          if (isSplit) setSidebarOpen(false);
          return isSplit;
        });
      }
      setSplitWidth((w) =>
        clampSplitWidth(
          w,
          vw,
          sidebarOpenRef.current && !shouldAutoCollapsePeerPane(vw),
        ),
      );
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
      setSplitWidth(
        computePointerSplitWidth(
          ev.clientX,
          window.innerWidth,
          sidebarOpen,
          isCompactViewport,
        ),
      );
    };

    const onUp = (ev: PointerEvent) => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      document.body.style.cursor = prevCursor;
      document.body.style.userSelect = prevSelect;
      setIsDraggingSplit(false);
      const finalWidth = computePointerSplitWidth(
        ev.clientX,
        window.innerWidth,
        sidebarOpen,
        isCompactViewport,
      );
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
    const def = getDefaultSplitWidth(sidebarOpen && !isCompactViewport);
    setSplitWidth(def);
    try {
      localStorage.setItem(SPLIT_WIDTH_KEY, String(def));
    } catch (err) {
      console.warn("[noexp/layout] failed to reset split width:", err);
    }
  };

  const anyDrawerOpen =
    sshDrawerOpen ||
    budgetDrawerOpen ||
    memoryDrawerOpen ||
    settingsDrawerOpen ||
    rulesDrawerOpen ||
    rolesDrawerOpen ||
    pluginsDrawerOpen ||
    diagnosticsOpen ||
    feedbackOpen ||
    monitorOpen ||
    skillsOpen ||
    schedulesOpen ||
    tasksOpen ||
    workspaceDrawerOpen ||
    workflowsDrawerOpen;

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
    modelPaletteOpen,
    setModelPaletteOpen,
    budgetDrawerOpen,
    setBudgetDrawerOpen,
    memoryDrawerOpen,
    setMemoryDrawerOpen,
    settingsDrawerOpen,
    setSettingsDrawerOpen,
    sshDrawerOpen,
    setSshDrawerOpen,
    rulesDrawerOpen,
    setRulesDrawerOpen,
    rolesDrawerOpen,
    setRolesDrawerOpen,
    pluginsDrawerOpen,
    setPluginsDrawerOpen,
    workflowsDrawerOpen,
    setWorkflowsDrawerOpen,
    anyDrawerOpen,
    closeAllOverlays,
    openRulesDrawer,
    openRolesDrawer,
    openPluginsDrawer,
    openSkillsDrawerExclusive,
    toggleSkillsDrawer,
    toggleSchedulesDrawer,
    toggleTasksDrawer,
    toggleDiagnosticsDrawer,
    toggleMonitorDrawer,
    toggleFeedbackDrawer,
    toggleMemoryDrawer,
    toggleModelPalette,
    toggleSidebar,
    toggleBudgetDrawer,
    toggleSshDrawer,
    toggleSettingsDrawer,
    togglePluginsDrawer,
    toggleWorkspaceDrawer,
    toggleWorkflowsDrawer,
  };
}

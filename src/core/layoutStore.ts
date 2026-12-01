/**
 * Single Source of Truth (M12 #6 & #7, M17):
 * Sole owner of:
 *   1. Global mutually-exclusive overlay visibility (`activeDrawer`, `modelPaletteOpen`)
 *      and consolidated hub tabs (`diagnosticsTab`, `tasksTab`).
 *   2. Canonical M17 dual-region workspace `layout` (persisted in `localStorage` per
 *      viewport width tier `wide` >= 1440px / `medium` 1024..1439px) and narrow-tier
 *      single-pane switcher (`narrowActivePane`).
 */
import { create } from "zustand";
import {
  canSwapPanels,
  createDefaultLayout,
  flipSidebarSide as flipSidebarSideModel,
  readPersistedLayout,
  resolveViewportTier,
  swapLayoutPanels,
  writePersistedLayout,
  type PanelKind,
  type ViewportTier,
  type WorkspaceLayout,
} from "@/core/layoutModel";

export type DrawerId =
  | "budget"
  | "memory"
  | "settings"
  | "ssh"
  | "rules"
  | "roles"
  | "plugins"
  | "diagnostics"
  | "skills"
  | "tasks"
  | "workspace";

export type DiagnosticsHubTab = "trace" | "monitor" | "feedback";
export type TasksHubTab = "tasks" | "workflows" | "schedules";

interface LayoutStoreState {
  activeDrawer: DrawerId | null;
  modelPaletteOpen: boolean;
  diagnosticsTab: DiagnosticsHubTab;
  tasksTab: TasksHubTab;
  viewportTier: ViewportTier;
  layout: WorkspaceLayout;
  narrowActivePane: PanelKind;
  openDrawer: (id: DrawerId) => void;
  toggleDrawer: (id: DrawerId) => void;
  closeDrawer: () => void;
  setDiagnosticsTab: (tab: DiagnosticsHubTab) => void;
  openDiagnosticsTab: (tab: DiagnosticsHubTab) => void;
  setTasksTab: (tab: TasksHubTab) => void;
  openTasksTab: (tab: TasksHubTab) => void;
  setModelPaletteOpen: (open: boolean) => void;
  toggleModelPalette: () => void;
  closeAllOverlays: () => void;
  setViewportWidth: (width: number) => void;
  swapPanels: () => void;
  flipSidebarSide: () => void;
  setSidebarOpen: (open: boolean) => void;
  setRegionWidths: (aWidth: number, bWidth: number, persist?: boolean) => void;
  resetLayout: () => void;
  setNarrowActivePane: (pane: PanelKind) => void;
}

function getInitialViewportTier(): ViewportTier {
  if (typeof window === "undefined") return "wide";
  return resolveViewportTier(window.innerWidth);
}

const initialTier = getInitialViewportTier();

export const useLayoutStore = create<LayoutStoreState>((set, get) => ({
  activeDrawer: null,
  modelPaletteOpen: false,
  diagnosticsTab: "trace",
  tasksTab: "tasks",
  viewportTier: initialTier,
  layout: readPersistedLayout(initialTier),
  narrowActivePane: "chat",

  openDrawer: (id) => set({ activeDrawer: id, modelPaletteOpen: false }),

  toggleDrawer: (id) => {
    if (get().activeDrawer === id) {
      set({ activeDrawer: null });
    } else {
      set({ activeDrawer: id, modelPaletteOpen: false });
    }
  },

  closeDrawer: () => set({ activeDrawer: null }),

  setDiagnosticsTab: (diagnosticsTab) => set({ diagnosticsTab }),

  openDiagnosticsTab: (diagnosticsTab) =>
    set({
      activeDrawer: "diagnostics",
      diagnosticsTab,
      modelPaletteOpen: false,
    }),

  setTasksTab: (tasksTab) => set({ tasksTab }),

  openTasksTab: (tasksTab) =>
    set({
      activeDrawer: "tasks",
      tasksTab,
      modelPaletteOpen: false,
    }),

  setModelPaletteOpen: (open) =>
    set(
      open
        ? { modelPaletteOpen: true, activeDrawer: null }
        : { modelPaletteOpen: false },
    ),

  toggleModelPalette: () => {
    if (get().modelPaletteOpen) {
      set({ modelPaletteOpen: false });
    } else {
      set({ modelPaletteOpen: true, activeDrawer: null });
    }
  },

  closeAllOverlays: () => set({ activeDrawer: null, modelPaletteOpen: false }),

  setViewportWidth: (width) => {
    const nextTier = resolveViewportTier(width);
    const prevTier = get().viewportTier;
    if (nextTier === prevTier) return;
    const nextLayout = readPersistedLayout(nextTier);
    set({
      viewportTier: nextTier,
      layout: nextLayout,
      narrowActivePane: nextTier === "narrow" ? "chat" : get().narrowActivePane,
    });
  },

  swapPanels: () => {
    const { viewportTier, layout } = get();
    if (!canSwapPanels(viewportTier)) return;
    const next = swapLayoutPanels(layout);
    writePersistedLayout(viewportTier, next);
    set({ layout: next });
  },

  flipSidebarSide: () => {
    const { viewportTier, layout } = get();
    const next = flipSidebarSideModel(layout);
    writePersistedLayout(viewportTier, next);
    set({ layout: next });
  },

  setSidebarOpen: (open) => {
    const { viewportTier, layout } = get();
    if (layout.sidebar.open === open) return;
    const next: WorkspaceLayout = {
      ...layout,
      sidebar: { ...layout.sidebar, open },
    };
    writePersistedLayout(viewportTier, next);
    set({ layout: next });
  },

  setRegionWidths: (aWidth, bWidth, persist = true) => {
    const { viewportTier, layout } = get();
    const total = aWidth + bWidth;
    const pctA = total > 0 ? Math.round(Math.min(72, Math.max(28, (aWidth / total) * 100))) : 50;
    const pctB = 100 - pctA;
    const next: WorkspaceLayout = {
      ...layout,
      regions: [
        { id: "a", width: pctA },
        { id: "b", width: pctB },
      ],
    };
    if (persist) {
      writePersistedLayout(viewportTier, next);
    }
    set({ layout: next });
  },

  resetLayout: () => {
    const { viewportTier } = get();
    const def = createDefaultLayout(viewportTier);
    writePersistedLayout(viewportTier, def);
    set({ layout: def });
  },

  setNarrowActivePane: (pane) => set({ narrowActivePane: pane }),
}));

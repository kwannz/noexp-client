/**
 * 职责：全局互斥抽屉/模型面板开关（`activeDrawer`、`modelPaletteOpen`）、双中枢激活页签及双区域工作台布局状态的唯一状态源。
 * 边界与依赖：仅依赖 `zustand` 与 `@/core/layoutModel`，无业务模块耦合。
 * 核心不变量/约束：所有抽屉显隐由此处单一管理（任何业务 store 禁止自持 `open` 状态）；打开抽屉与模型面板严格互斥。
 */
import { create } from "zustand";
import {
  canSwapPanels,
  createDefaultLayout,
  flipSidebarSide as flipSidebarSideModel,
  normalizeRegionWidths,
  readPersistedLayout,
  resolveViewportTier,
  swapLayoutPanels,
  writePersistedLayout,
  type PanelKind,
  type SplitPaneTab,
  type ViewportTier,
  type WorkspaceLayout,
} from "@/core/layoutModel";

export type DrawerId =
  | "budget"
  | "memory"
  | "settings"
  | "rules"
  | "roles"
  | "plugins"
  | "diagnostics"
  | "skills"
  | "tasks";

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
  splitOpen: boolean;
  splitTab: SplitPaneTab;
  setSplitOpen: (open: boolean | ((previous: boolean) => boolean)) => void;
  setSplitTab: (tab: SplitPaneTab | ((previous: SplitPaneTab) => SplitPaneTab)) => void;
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
  collapseCompactSidebar: () => void;
  setViewportWidth: (width: number) => void;
  swapPanels: () => void;
  flipSidebarSide: () => void;
  setSidebarOpen: (open: boolean) => void;
  setRegionWidths: (aWidth: number, bWidth: number, persist?: boolean) => void;
  resetLayout: () => void;
  setNarrowActivePane: (pane: PanelKind) => void;
}

const initialTier: ViewportTier = typeof window === "undefined" ? "wide" : resolveViewportTier(window.innerWidth);

export const useLayoutStore = create<LayoutStoreState>((set, get) => ({
  activeDrawer: null,
  modelPaletteOpen: false,
  diagnosticsTab: "trace",
  tasksTab: "tasks",
  viewportTier: initialTier,
  layout: readPersistedLayout(initialTier),
  narrowActivePane: "chat",
  splitOpen: false,
  splitTab: "files",

  setSplitOpen: (next) =>
    set((state) => {
      const open = typeof next === "function" ? next(state.splitOpen) : next;
      const pane = state.narrowActivePane;
      return {
        splitOpen: open,
        narrowActivePane: state.viewportTier !== "narrow" ? pane : open ? "workspace" : pane === "workspace" ? "chat" : pane,
      };
    }),
  setSplitTab: (next) => set((state) => ({ splitTab: typeof next === "function" ? next(state.splitTab) : next })),
  openDrawer: (id) => set({ activeDrawer: id, modelPaletteOpen: false }),
  toggleDrawer: (id) =>
    set(get().activeDrawer === id ? { activeDrawer: null } : { activeDrawer: id, modelPaletteOpen: false }),
  closeDrawer: () => set({ activeDrawer: null }),
  setDiagnosticsTab: (diagnosticsTab) => set({ diagnosticsTab }),
  openDiagnosticsTab: (diagnosticsTab) => set({ activeDrawer: "diagnostics", diagnosticsTab, modelPaletteOpen: false }),
  setTasksTab: (tasksTab) => set({ tasksTab }),
  openTasksTab: (tasksTab) => set({ activeDrawer: "tasks", tasksTab, modelPaletteOpen: false }),
  setModelPaletteOpen: (open) => set(open ? { modelPaletteOpen: true, activeDrawer: null } : { modelPaletteOpen: false }),
  toggleModelPalette: () =>
    set(get().modelPaletteOpen ? { modelPaletteOpen: false } : { modelPaletteOpen: true, activeDrawer: null }),
  closeAllOverlays: () => set({ activeDrawer: null, modelPaletteOpen: false }),
  collapseCompactSidebar: () => {
    if (get().viewportTier === "narrow") get().setSidebarOpen(false);
  },

  setViewportWidth: (width) => {
    const nextTier = resolveViewportTier(width);
    if (nextTier !== get().viewportTier) set({ viewportTier: nextTier, layout: readPersistedLayout(nextTier) });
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
    const next: WorkspaceLayout = { ...layout, sidebar: { ...layout.sidebar, open } };
    writePersistedLayout(viewportTier, next);
    set({ layout: next });
  },

  setRegionWidths: (aWidth, bWidth, persist = true) => {
    const { viewportTier, layout } = get();
    const [pctA, pctB] = normalizeRegionWidths(aWidth, bWidth);
    const next: WorkspaceLayout = {
      ...layout,
      regions: [
        { id: "a", width: pctA },
        { id: "b", width: pctB },
      ],
    };
    if (persist) writePersistedLayout(viewportTier, next);
    set({ layout: next });
  },

  resetLayout: () => {
    const { viewportTier } = get();
    const def = createDefaultLayout(viewportTier);
    writePersistedLayout(viewportTier, def);
    set({ layout: def });
  },

  setNarrowActivePane: (pane) =>
    set((state) => ({ narrowActivePane: pane, splitOpen: pane === "workspace" || state.splitOpen })),
}));

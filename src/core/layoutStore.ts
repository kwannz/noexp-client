/**
 * 职责：实体页面、全局抽屉/模型面板和工作台布局的唯一状态源。
 * 边界与依赖：仅依赖 `zustand` 与 `@/core/layoutModel`，无业务模块耦合。
 * 核心不变量：页面独立于覆盖层；历史导航保留设置草稿，抽屉与模型面板互斥。
 */
import { create } from "zustand";
import {
  canSwapPanels,
  createDefaultLayout,
  flipSidebarSide as flipSidebarSideModel,
  normalizeRegionWidths,
  readPersistedLayout,
  resolveViewportTier,
  shouldAutoCollapsePeerPane,
  swapLayoutPanels,
  writePersistedLayout,
  type PanelKind,
  type SidebarSide,
  type SplitPaneTab,
  type ViewportTier,
  type WorkspaceLayout,
} from "@/core/layoutModel";

export type EntityPageId = "roles" | "plugins" | "skills";
export type DrawerId = "budget" | "memory" | "settings" | "tasks" | "feedback";
export type DiagnosticsHubTab = "trace" | "monitor";
export type TasksHubTab = "tasks" | "workflows" | "schedules";
export type SettingsSectionId = "account" | "general" | "instructions" | "rules" | "developer";

interface LayoutStoreState {
  activeDrawer: DrawerId | null;
  activePage: EntityPageId | null;
  settingsSection: SettingsSectionId;
  setActivePage: (page: EntityPageId | null) => void;
  setSettingsSection: (section: SettingsSectionId) => void;
  openSettingsSection: (section: SettingsSectionId, diagnosticsTab?: DiagnosticsHubTab) => void;
  modelPaletteOpen: boolean;
  diagnosticsTab: DiagnosticsHubTab;
  tasksTab: TasksHubTab;
  viewportTier: ViewportTier;
  viewportWidth: number;
  layout: WorkspaceLayout;
  narrowActivePane: PanelKind;
  splitOpen: boolean;
  splitTab: SplitPaneTab;
  setSplitOpen: (open: boolean | ((previous: boolean) => boolean)) => void;
  setSplitTab: (tab: SplitPaneTab | ((previous: SplitPaneTab) => SplitPaneTab)) => void;
  openDrawer: (id: DrawerId) => void;
  closeDrawer: () => void;
  setDiagnosticsTab: (tab: DiagnosticsHubTab) => void;
  setTasksTab: (tab: TasksHubTab) => void;
  openTasksTab: (tab: TasksHubTab) => void;
  setModelPaletteOpen: (open: boolean) => void;
  toggleModelPalette: () => void;
  closeAllOverlays: () => void;
  collapseCompactSidebar: () => void;
  setViewportWidth: (width: number) => void;
  swapPanels: () => void;
  flipSidebarSide: () => void;
  setSidebarSide: (side: SidebarSide) => void;
  setSidebarOpen: (open: boolean) => void;
  setRegionWidths: (aWidth: number, bWidth: number, persist?: boolean) => void;
  resetLayout: () => void;
  setNarrowActivePane: (pane: PanelKind) => void;
}

const initialTier: ViewportTier = typeof window === "undefined" ? "wide" : resolveViewportTier(window.innerWidth);

export const useLayoutStore = create<LayoutStoreState>((set, get) => {
  const commit = (next: WorkspaceLayout, persist = true) => {
    if (persist) writePersistedLayout(get().viewportTier, next);
    set({ layout: next });
  };
  return {
    activeDrawer: null,
    activePage: null,
    settingsSection: "account",
    setActivePage: (activePage) => set({ activePage }),
    setSettingsSection: (settingsSection) => set({ settingsSection }),
    openSettingsSection: (settingsSection, diagnosticsTab) => set({
      activeDrawer: "settings",
      settingsSection,
      modelPaletteOpen: false,
      ...(diagnosticsTab === undefined ? {} : { diagnosticsTab }),
    }),
    modelPaletteOpen: false,
    diagnosticsTab: "trace",
    tasksTab: "tasks",
    viewportTier: initialTier,
    viewportWidth: typeof window === "undefined" ? 1440 : window.innerWidth,
    layout: readPersistedLayout(initialTier),
    narrowActivePane: "chat",
    splitOpen: false,
    splitTab: "files",

    setSplitOpen: (next) => set((state) => {
      const open = typeof next === "function" ? next(state.splitOpen) : next;
      const pane = state.narrowActivePane;
      const collapse = open && shouldAutoCollapsePeerPane(state.viewportWidth);
      const layout = collapse ? { ...state.layout, sidebar: { ...state.layout.sidebar, open: false } } : state.layout;
      if (layout !== state.layout) writePersistedLayout(state.viewportTier, layout);
      return {
        layout,
        ...(collapse && state.viewportTier === "narrow" ? { activeDrawer: null, modelPaletteOpen: false } : {}),
        splitOpen: open,
        narrowActivePane: state.viewportTier !== "narrow" ? pane : open ? "workspace" : pane === "workspace" ? "chat" : pane,
      };
    }),
    setSplitTab: (next) => set((state) => ({ splitTab: typeof next === "function" ? next(state.splitTab) : next })),
    openDrawer: (id) => set({ activeDrawer: id, modelPaletteOpen: false }),
    closeDrawer: () => set({ activeDrawer: null }),
    setDiagnosticsTab: (diagnosticsTab) => set({ diagnosticsTab }),
    setTasksTab: (tasksTab) => set({ tasksTab }),
    openTasksTab: (tasksTab) => set({ activeDrawer: "tasks", tasksTab, modelPaletteOpen: false }),
    setModelPaletteOpen: (open) => set(open ? { modelPaletteOpen: true, activeDrawer: null } : { modelPaletteOpen: false }),
    toggleModelPalette: () => set(get().modelPaletteOpen ? { modelPaletteOpen: false } : { modelPaletteOpen: true, activeDrawer: null }),
    closeAllOverlays: () => set({ activeDrawer: null, modelPaletteOpen: false }),
    collapseCompactSidebar: () => { if (get().viewportTier === "narrow") get().setSidebarOpen(false); },
    setViewportWidth: (width) => {
      const nextTier = resolveViewportTier(width);
      if (nextTier !== get().viewportTier) set({ viewportTier: nextTier, viewportWidth: width, layout: readPersistedLayout(nextTier) });
      else if (width !== get().viewportWidth) set({ viewportWidth: width });
    },
    swapPanels: () => {
      const { viewportTier, layout } = get();
      if (canSwapPanels(viewportTier)) commit(swapLayoutPanels(layout));
    },
    flipSidebarSide: () => commit(flipSidebarSideModel(get().layout)),
    setSidebarSide: (side) => {
      const { layout } = get();
      if (layout.sidebar.side === side) return;
      commit({ ...layout, sidebar: { ...layout.sidebar, side } });
    },
    setSidebarOpen: (open) => {
      const { layout } = get();
      if (layout.sidebar.open !== open) commit({ ...layout, sidebar: { ...layout.sidebar, open } });
    },
    setRegionWidths: (aWidth, bWidth, persist = true) => {
      const [pctA, pctB] = normalizeRegionWidths(aWidth, bWidth);
      commit({ ...get().layout, regions: [{ id: "a", width: pctA }, { id: "b", width: pctB }] }, persist);
    },
    resetLayout: () => commit(createDefaultLayout(get().viewportTier)),
    setNarrowActivePane: (pane) => set((state) => ({ narrowActivePane: pane, splitOpen: pane === "workspace" || state.splitOpen })),
  };
});

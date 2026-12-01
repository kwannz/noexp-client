/**
 * Single Source of Truth (M12 #6 & #7):
 * Sole owner of global mutually-exclusive overlay visibility (`activeDrawer`,
 * `modelPaletteOpen`) and internal tab selection for consolidated hubs
 * (`diagnosticsTab`, `tasksTab`). Individual feature stores MUST NOT hold
 * `open` or `drawerOpen` booleans; all slide-over drawers read
 * `activeDrawer === id` and share one unified `DrawerBackdrop` in `AppDrawers.tsx`.
 */
import { create } from "zustand";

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
}

export const useLayoutStore = create<LayoutStoreState>((set, get) => ({
  activeDrawer: null,
  modelPaletteOpen: false,
  diagnosticsTab: "trace",
  tasksTab: "tasks",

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
}));

/**
 * Single Source of Truth (M12 #6):
 * Sole owner of global mutually-exclusive overlay visibility (`activeDrawer`,
 * `modelPaletteOpen`). Individual feature stores MUST NOT hold `open` or
 * `drawerOpen` booleans; all slide-over drawers read `activeDrawer === id`
 * and share one unified `DrawerBackdrop` mounted in `AppDrawers.tsx`.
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
  | "monitor"
  | "feedback"
  | "skills"
  | "schedules"
  | "tasks"
  | "workspace"
  | "workflows";

interface LayoutStoreState {
  activeDrawer: DrawerId | null;
  modelPaletteOpen: boolean;
  openDrawer: (id: DrawerId) => void;
  toggleDrawer: (id: DrawerId) => void;
  closeDrawer: () => void;
  setModelPaletteOpen: (open: boolean) => void;
  toggleModelPalette: () => void;
  closeAllOverlays: () => void;
}

export const useLayoutStore = create<LayoutStoreState>((set, get) => ({
  activeDrawer: null,
  modelPaletteOpen: false,

  openDrawer: (id) => set({ activeDrawer: id, modelPaletteOpen: false }),

  toggleDrawer: (id) => {
    if (get().activeDrawer === id) {
      set({ activeDrawer: null });
    } else {
      set({ activeDrawer: id, modelPaletteOpen: false });
    }
  },

  closeDrawer: () => set({ activeDrawer: null }),

  setModelPaletteOpen: (open) =>
    set(open ? { modelPaletteOpen: true, activeDrawer: null } : { modelPaletteOpen: false }),

  toggleModelPalette: () => {
    if (get().modelPaletteOpen) {
      set({ modelPaletteOpen: false });
    } else {
      set({ modelPaletteOpen: true, activeDrawer: null });
    }
  },

  closeAllOverlays: () => set({ activeDrawer: null, modelPaletteOpen: false }),
}));

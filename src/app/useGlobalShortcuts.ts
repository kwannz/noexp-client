import { useEffect } from "react";
import type { DrawerId } from "@/core/layoutStore";

export type EscapeSurfaceId =
  | "modelPalette"
  | DrawerId
  | "compactSplit"
  | "compactSidebar";

export interface EscapeStackState {
  modelPaletteOpen: boolean;
  activeDrawer: DrawerId | null;
  isCompactViewport: boolean;
  splitOpen: boolean;
  sidebarOpen: boolean;
}

/**
 * Pure priority resolver for the top-most dismissible UI surface on Escape.
 * Never cancels an active run stream.
 */
export function resolveTopEscapeSurface(
  state: EscapeStackState,
): EscapeSurfaceId | null {
  if (state.modelPaletteOpen) return "modelPalette";
  if (state.activeDrawer) return state.activeDrawer;
  if (state.isCompactViewport && state.splitOpen) return "compactSplit";
  if (state.isCompactViewport && state.sidebarOpen) return "compactSidebar";
  return null;
}

export interface UseGlobalShortcutsParams extends EscapeStackState {
  setModelPaletteOpen: (open: boolean) => void;
  onCloseDrawer: () => void;
  setSplitOpen: (open: boolean) => void;
  setSidebarOpen: (open: boolean) => void;
  toggleModelPalette: () => void;
  toggleSidebar: () => void;
  toggleSettingsDrawer: () => void;
  onNewChat: () => Promise<void>;
}

// Global keyboard shortcuts & unified top-most Escape stack
export function useGlobalShortcuts(params: UseGlobalShortcutsParams) {
  const {
    modelPaletteOpen,
    setModelPaletteOpen,
    activeDrawer,
    onCloseDrawer,
    isCompactViewport,
    splitOpen,
    setSplitOpen,
    sidebarOpen,
    setSidebarOpen,
    toggleModelPalette,
    toggleSidebar,
    toggleSettingsDrawer,
    onNewChat,
  } = params;

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (mod && e.key.toLowerCase() === "k") {
        e.preventDefault();
        toggleModelPalette();
        return;
      }
      if (mod && e.shiftKey && e.key.toLowerCase() === "o") {
        e.preventDefault();
        void onNewChat();
        return;
      }
      if (mod && (e.key.toLowerCase() === "b" || e.key === "\\")) {
        e.preventDefault();
        toggleSidebar();
        return;
      }
      if (mod && e.key === ",") {
        e.preventDefault();
        toggleSettingsDrawer();
        return;
      }
      if (e.key === "Escape") {
        const top = resolveTopEscapeSurface({
          modelPaletteOpen,
          activeDrawer,
          isCompactViewport,
          splitOpen,
          sidebarOpen,
        });
        if (!top) return;

        e.preventDefault();
        if (top === "modelPalette") {
          setModelPaletteOpen(false);
        } else if (top === "compactSplit") {
          setSplitOpen(false);
        } else if (top === "compactSidebar") {
          setSidebarOpen(false);
        } else {
          onCloseDrawer();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    activeDrawer,
    isCompactViewport,
    modelPaletteOpen,
    onCloseDrawer,
    onNewChat,
    setModelPaletteOpen,
    setSidebarOpen,
    setSplitOpen,
    sidebarOpen,
    splitOpen,
    toggleModelPalette,
    toggleSettingsDrawer,
    toggleSidebar,
  ]);
}

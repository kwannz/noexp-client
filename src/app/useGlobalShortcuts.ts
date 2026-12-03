import { useEffect } from "react";
import type { DrawerId } from "@/core/layoutStore";
import { toggleDrawerTool, toolForShortcut } from "@/app/toolRegistry";
import { isImeComposing } from "@/ui/ime";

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

export interface SwapShortcutEventLike {
  metaKey: boolean;
  ctrlKey: boolean;
  shiftKey: boolean;
  key: string;
  code?: string;
}

/**
 * Recognizes Cmd/Ctrl+Shift+\ (M17 panel swap shortcut).
 * Handles both `key === "\\"` and `key === "|"` (US Shift+\) as well as `code === "Backslash"`.
 */
export function isPanelSwapShortcut(e: SwapShortcutEventLike): boolean {
  const mod = e.metaKey || e.ctrlKey;
  if (!mod || !e.shiftKey) return false;
  return e.code === "Backslash" || e.key === "\\" || e.key === "|";
}

export interface UseGlobalShortcutsParams extends EscapeStackState {
  /** While the global search dialog is open it owns the keyboard (CREAO-01). */
  searchOpen: boolean;
  onOpenSearch: () => void;
  setModelPaletteOpen: (open: boolean) => void;
  onCloseDrawer: () => void;
  setSplitOpen: (open: boolean) => void;
  setSidebarOpen: (open: boolean) => void;
  toggleModelPalette: () => void;
  toggleSidebar: () => void;
  onNewChat: () => Promise<void>;
  onSwapPanels?: () => void;
}

// Global keyboard shortcuts & unified top-most Escape stack
export function useGlobalShortcuts(params: UseGlobalShortcutsParams) {
  const {
    searchOpen,
    onOpenSearch,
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
    onNewChat,
    onSwapPanels,
  } = params;

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (isImeComposing(e)) return;
      const mod = e.metaKey || e.ctrlKey;
      if (searchOpen) return;
      if (mod && e.shiftKey && !e.altKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        onOpenSearch();
        return;
      }
      if (isPanelSwapShortcut(e)) {
        if (!isCompactViewport && splitOpen && onSwapPanels) {
          e.preventDefault();
          onSwapPanels();
        }
        return;
      }
      if (mod && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        toggleModelPalette();
        return;
      }
      if (mod && e.shiftKey && !e.altKey && e.key.toLowerCase() === "o") {
        e.preventDefault();
        void onNewChat();
        return;
      }
      // Keep Alt/Option unblocked for `\` so European layouts that require Option for backslash still toggle the sidebar.
      if (mod && !e.shiftKey && ((!e.altKey && e.key.toLowerCase() === "b") || e.key === "\\")) {
        e.preventDefault();
        toggleSidebar();
        return;
      }
      // Tool shortcuts come from the tool registry (UI-04).
      const tool = toolForShortcut(e);
      if (tool) {
        e.preventDefault();
        toggleDrawerTool(tool.id);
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
    onOpenSearch,
    onSwapPanels,
    searchOpen,
    setModelPaletteOpen,
    setSidebarOpen,
    setSplitOpen,
    sidebarOpen,
    splitOpen,
    toggleModelPalette,
    toggleSidebar,
  ]);
}

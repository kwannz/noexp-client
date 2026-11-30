import { useEffect } from "react";

interface UseGlobalShortcutsParams {
  modelPaletteOpen: boolean;
  setModelPaletteOpen: (open: boolean) => void;
  settingsDrawerOpen: boolean;
  setSettingsDrawerOpen: (open: boolean) => void;
  sshDrawerOpen: boolean;
  setSshDrawerOpen: (open: boolean) => void;
  budgetDrawerOpen: boolean;
  setBudgetDrawerOpen: (open: boolean) => void;
  isCompactViewport: boolean;
  splitOpen: boolean;
  setSplitOpen: (open: boolean) => void;
  sidebarOpen: boolean;
  setSidebarOpen: (open: boolean) => void;
  toggleModelPalette: () => void;
  toggleSidebar: () => void;
  toggleSettingsDrawer: () => void;
  onNewChat: () => Promise<void>;
}

// Global keyboard shortcuts & unified top-most Escape stack
export function useGlobalShortcuts({
  modelPaletteOpen,
  setModelPaletteOpen,
  settingsDrawerOpen,
  setSettingsDrawerOpen,
  sshDrawerOpen,
  setSshDrawerOpen,
  budgetDrawerOpen,
  setBudgetDrawerOpen,
  isCompactViewport,
  splitOpen,
  setSplitOpen,
  sidebarOpen,
  setSidebarOpen,
  toggleModelPalette,
  toggleSidebar,
  toggleSettingsDrawer,
  onNewChat,
}: UseGlobalShortcutsParams) {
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
        // Close ONLY the top-most surface (never cancels streaming)
        if (modelPaletteOpen) {
          e.preventDefault();
          setModelPaletteOpen(false);
        } else if (settingsDrawerOpen) {
          e.preventDefault();
          setSettingsDrawerOpen(false);
        } else if (sshDrawerOpen) {
          e.preventDefault();
          setSshDrawerOpen(false);
        } else if (budgetDrawerOpen) {
          e.preventDefault();
          setBudgetDrawerOpen(false);
        } else if (isCompactViewport && splitOpen) {
          e.preventDefault();
          setSplitOpen(false);
        } else if (isCompactViewport && sidebarOpen) {
          e.preventDefault();
          setSidebarOpen(false);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    budgetDrawerOpen,
    isCompactViewport,
    modelPaletteOpen,
    onNewChat,
    setBudgetDrawerOpen,
    setModelPaletteOpen,
    setSettingsDrawerOpen,
    setSidebarOpen,
    setSplitOpen,
    setSshDrawerOpen,
    settingsDrawerOpen,
    sidebarOpen,
    splitOpen,
    sshDrawerOpen,
    toggleModelPalette,
    toggleSettingsDrawer,
    toggleSidebar,
  ]);
}

/**
 * 职责：全局键盘快捷键与按优先级逐层收起覆盖层的统一 `Escape` 栈（绝不误取消流式运行）。
 * 边界与依赖：归属 `src/app/`，读取 `./toolRegistry` 工具快捷键表并驱动顶层布局开关。
 * 核心不变量/约束：通过 `useLayoutEffect` 同步挂载监听器保证入口可见即可响应；全局搜索打开时独占键盘；`Escape` 严格按优先级弹栈。
 */
import { isImeComposing } from "@/ui/ime";
import { useLayoutEffect } from "react";
import type { DrawerId, EntityPageId } from "@/core/layoutStore";
import { toggleTool, toolForShortcut } from "@/app/toolRegistry";

export type EscapeSurfaceId = "modelPalette" | DrawerId | EntityPageId | "compactSplit" | "compactSidebar";

export interface EscapeStackState {
  modelPaletteOpen: boolean;
  activeDrawer: DrawerId | null;
  activePage?: EntityPageId | null;
  isCompactViewport: boolean;
  splitOpen: boolean;
  sidebarOpen: boolean;
}

export function resolveTopEscapeSurface(state: EscapeStackState): EscapeSurfaceId | null {
  if (state.modelPaletteOpen) return "modelPalette";
  if (state.activeDrawer) return state.activeDrawer;
  if (state.activePage) return state.activePage;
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

export function isPanelSwapShortcut(e: SwapShortcutEventLike): boolean {
  return (e.metaKey || e.ctrlKey) && e.shiftKey && (e.code === "Backslash" || e.key === "\\" || e.key === "|");
}

export interface UseGlobalShortcutsParams extends EscapeStackState {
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
  onToggleToolOutputs?: () => void;
  onToggleThinkingBlocks?: () => void;
  onCycleModel?: (delta: 1 | -1) => void;
  onCopyLastReply?: () => void;
  onEscapeStreaming?: () => void;
}

export function useGlobalShortcuts(p: UseGlobalShortcutsParams) {
  useLayoutEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (p.searchOpen || isImeComposing(e)) return;
      const mod = e.metaKey || e.ctrlKey;
      const key = e.key.toLowerCase();
      if (mod && e.shiftKey && !e.altKey && key === "f") {
        e.preventDefault();
        p.onOpenSearch();
        return;
      }
      if (isPanelSwapShortcut(e)) {
        if (!p.isCompactViewport && p.splitOpen && p.onSwapPanels) {
          e.preventDefault();
          p.onSwapPanels();
        }
        return;
      }
      if (mod && !e.shiftKey && !e.altKey && key === "k") { e.preventDefault(); p.toggleModelPalette(); return; }
      if (e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey && key === "l") { e.preventDefault(); p.toggleModelPalette(); return; }
      if (e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey && key === "o" && p.onToggleToolOutputs) { e.preventDefault(); p.onToggleToolOutputs(); return; }
      if (e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey && key === "t" && p.onToggleThinkingBlocks) { e.preventDefault(); p.onToggleThinkingBlocks(); return; }
      if (e.ctrlKey && !e.metaKey && !e.altKey && key === "p" && p.onCycleModel) { e.preventDefault(); p.onCycleModel(e.shiftKey ? -1 : 1); return; }
      if (e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey && key === "x" && p.onCopyLastReply) {
        const sel = typeof window !== "undefined" ? window.getSelection()?.toString() ?? "" : "";
        const target = e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLInputElement ? e.target : null;
        const inputHasSel = Boolean(target && target.selectionStart !== target.selectionEnd);
        if (!sel && !inputHasSel) { e.preventDefault(); p.onCopyLastReply(); return; }
      }
      if (mod && e.shiftKey && !e.altKey && key === "o") { e.preventDefault(); void p.onNewChat(); return; }
      if (mod && !e.shiftKey && ((!e.altKey && key === "b") || e.key === "\\")) { e.preventDefault(); p.toggleSidebar(); return; }
      const tool = toolForShortcut(e);
      if (tool) { e.preventDefault(); toggleTool(tool.id); return; }
      if (e.key === "Escape") {
        const top = resolveTopEscapeSurface(p);
        if (top) {
          e.preventDefault();
          if (top === "modelPalette") p.setModelPaletteOpen(false);
          else if (top === "compactSplit") p.setSplitOpen(false);
          else if (top === "compactSidebar") p.setSidebarOpen(false);
          else p.onCloseDrawer();
          return;
        }
        if (!e.defaultPrevented && p.onEscapeStreaming) {
          e.preventDefault();
          p.onEscapeStreaming();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    p.activeDrawer, p.activePage, p.isCompactViewport, p.modelPaletteOpen, p.onCloseDrawer, p.onCopyLastReply,
    p.onCycleModel, p.onEscapeStreaming, p.onNewChat, p.onOpenSearch, p.onSwapPanels, p.onToggleThinkingBlocks,
    p.onToggleToolOutputs, p.searchOpen, p.setModelPaletteOpen, p.setSidebarOpen, p.setSplitOpen,
    p.sidebarOpen, p.splitOpen, p.toggleModelPalette, p.toggleSidebar,
  ]);
}

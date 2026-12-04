/**
 * 职责：记忆宫殿注册表、当前选中宫殿、会话级挂载列表（`mountedByConversation`）与已加载记忆条目的唯一状态源。
 * 边界与依赖：仅依赖 `zustand`、`@/core/bindings` 与 `./memoryLogic`；抽屉显隐归 `useLayoutStore`。
 * 核心不变量/约束：严格保持“多读单写”挂载顺序不变量——`mountedByConversation[convId][0]` 始终为该会话唯一默认写入宫殿。
 */
import { create } from "zustand";
import type { MemoryEntry, PalaceConfig } from "@/core/bindings";
import { setDefaultWritablePalace, toggleMountPalace } from "@/features/memory/memoryLogic";

interface MemoryStoreState {
  palaces: PalaceConfig[];
  activePalaceId: string | null;
  mountedByConversation: Record<string, string[]>;
  entries: MemoryEntry[];
  setPalaces: (palaces: PalaceConfig[]) => void;
  setActivePalaceId: (palaceId: string | null) => void;
  setMountedForConversation: (conversationId: string, palaceIds: string[]) => void;
  toggleMountForConversation: (conversationId: string, palaceId: string) => string[];
  setWritableForConversation: (conversationId: string, palaceId: string) => string[];
  setEntries: (entries: MemoryEntry[]) => void;
  removeEntry: (entryId: string) => void;
}

export const useMemoryStore = create<MemoryStoreState>((set, get) => ({
  palaces: [],
  activePalaceId: null,
  mountedByConversation: {},
  entries: [],

  setPalaces: (palaces) =>
    set((state) => ({
      palaces,
      activePalaceId:
        state.activePalaceId && palaces.some((p) => p.id === state.activePalaceId)
          ? state.activePalaceId
          : (palaces[0]?.id ?? null),
    })),

  setActivePalaceId: (activePalaceId) => set({ activePalaceId }),

  setMountedForConversation: (conversationId, palaceIds) =>
    set((state) => ({
      mountedByConversation: { ...state.mountedByConversation, [conversationId]: [...palaceIds] },
    })),

  toggleMountForConversation: (conversationId, palaceId) => {
    const next = toggleMountPalace(get().mountedByConversation[conversationId] ?? [], palaceId);
    set((state) => ({ mountedByConversation: { ...state.mountedByConversation, [conversationId]: next } }));
    return next;
  },

  setWritableForConversation: (conversationId, palaceId) => {
    const next = setDefaultWritablePalace(get().mountedByConversation[conversationId] ?? [], palaceId);
    set((state) => ({ mountedByConversation: { ...state.mountedByConversation, [conversationId]: next } }));
    return next;
  },

  setEntries: (entries) => set({ entries }),
  removeEntry: (entryId) => set((state) => ({ entries: state.entries.filter((e) => e.id !== entryId) })),
}));

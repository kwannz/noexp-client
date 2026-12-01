/**
 * Single Source of Truth (M12 #6):
 * Sole owner of memory palace registry (`palaces`), active palace selection,
 * per-conversation mount lists (`mountedByConversation`), and loaded entries.
 */
import { create } from "zustand";
import type { MemoryEntry, PalaceConfig } from "@/core/bindings";
import {
  setDefaultWritablePalace,
  toggleMountPalace,
} from "@/features/memory/memoryLogic";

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

  setActivePalaceId: (palaceId) => set({ activePalaceId: palaceId }),

  setMountedForConversation: (conversationId, palaceIds) =>
    set((state) => ({
      mountedByConversation: {
        ...state.mountedByConversation,
        [conversationId]: [...palaceIds],
      },
    })),

  toggleMountForConversation: (conversationId, palaceId) => {
    const current = get().mountedByConversation[conversationId] ?? [];
    const next = toggleMountPalace(current, palaceId);
    set((state) => ({
      mountedByConversation: {
        ...state.mountedByConversation,
        [conversationId]: next,
      },
    }));
    return next;
  },

  setWritableForConversation: (conversationId, palaceId) => {
    const current = get().mountedByConversation[conversationId] ?? [];
    const next = setDefaultWritablePalace(current, palaceId);
    set((state) => ({
      mountedByConversation: {
        ...state.mountedByConversation,
        [conversationId]: next,
      },
    }));
    return next;
  },

  setEntries: (entries) => set({ entries }),

  removeEntry: (entryId) =>
    set((state) => ({
      entries: state.entries.filter((e) => e.id !== entryId),
    })),
}));

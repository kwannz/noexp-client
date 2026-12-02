/**
 * Single Source of Truth (M12 #6):
 * Sole owner of the skills library filters and CRUD/import state
 * (`categoryFilter`, `tagFilter`, `searchQuery`). The skills list itself is
 * owned by `useSkillsCatalog`; drawer visibility by `useLayoutStore`.
 */
import { create } from "zustand";
import type { Skill } from "@/core/bindings";
import { extractErrorMessage } from "@/core/errors";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { ipc } from "@/core/transport";
import {
  parseImportedSkills,
  type SkillCategoryFilter,
} from "@/features/skills/skillLogic";

interface SkillsStoreState {
  loading: boolean;
  saving: boolean;
  error: string | null;
  notice: string | null;
  categoryFilter: SkillCategoryFilter;
  tagFilter: string | null;
  searchQuery: string;

  clearFeedback: () => void;
  setCategoryFilter: (cat: SkillCategoryFilter) => void;
  setTagFilter: (tag: string | null) => void;
  setSearchQuery: (q: string) => void;
  refresh: () => Promise<void>;
  saveSkill: (preset: Skill) => Promise<Skill | null>;
  deleteSkill: (skillId: string) => Promise<boolean>;
  importFromText: (rawText: string) => Promise<number | null>;
}

export const useSkillsStore = create<SkillsStoreState>((set, get) => ({
  loading: false,
  saving: false,
  error: null,
  notice: null,
  categoryFilter: "all",
  tagFilter: null,
  searchQuery: "",

  clearFeedback: () => set({ error: null, notice: null }),

  setCategoryFilter: (categoryFilter) => set({ categoryFilter }),

  setTagFilter: (tagFilter) => set({ tagFilter }),

  setSearchQuery: (searchQuery) => set({ searchQuery }),

  refresh: async () => {
    set({ loading: true, error: null });
    try {
      await useSkillsCatalog.getState().refresh();
      set({ loading: false });
    } catch (err) {
      set({ error: extractErrorMessage(err), loading: false });
    }
  },

  saveSkill: async (preset) => {
    set({ saving: true, error: null, notice: null });
    try {
      const saved = await ipc.saveSkill({
        ...preset,
        updatedAt: new Date().toISOString(),
      });
      useSkillsCatalog.getState().upsert(saved);
      set({ saving: false, notice: "saved" });
      return saved;
    } catch (err) {
      set({ saving: false, error: extractErrorMessage(err) });
      return null;
    }
  },

  deleteSkill: async (skillId) => {
    set({ saving: true, error: null, notice: null });
    try {
      const ok = await ipc.deleteSkill(skillId);
      if (ok) useSkillsCatalog.getState().remove(skillId);
      set({ saving: false, notice: ok ? "deleted" : null });
      return ok;
    } catch (err) {
      set({ saving: false, error: extractErrorMessage(err) });
      return false;
    }
  },

  importFromText: async (rawText) => {
    const parsed = parseImportedSkills(rawText);
    if (!parsed.ok) {
      set({ error: parsed.error, notice: null });
      return null;
    }
    set({ saving: true, error: null, notice: null });
    try {
      const imported = await ipc.importSkills(parsed.skills);
      await get().refresh();
      set({ saving: false, notice: `imported:${imported.length}` });
      return imported.length;
    } catch (err) {
      set({ saving: false, error: extractErrorMessage(err) });
      return null;
    }
  },
}));

/**
 * 职责：技能库筛选状态与增删改/导入动作的唯一状态源（列表实体由 `useSkillsCatalog` 持有）。
 * 边界与依赖：基于 `@/core/createResourceStore`，依赖 `@/core/skillsCatalog`、`@/core/transport` 与 `./skillLogic`，抽屉显隐归 `useLayoutStore`。
 * 核心不变量/约束：`saveSkill`/`deleteSkill` 原地同步 `useSkillsCatalog` 而不触发多余全量拉取；并发 `refresh` 受代际守卫保护。
 */
import type { Skill } from "@/core/bindings";
import { createResourceStore } from "@/core/createResourceStore";
import { useSkillsCatalog } from "@/core/skillsCatalog";
import { ipc } from "@/core/transport";
import { parseImportedSkills, type SkillCategoryFilter } from "@/features/skills/skillLogic";

interface SkillsStoreFields {
  categoryFilter: SkillCategoryFilter;
  tagFilter: string | null;
  searchQuery: string;
  setCategoryFilter: (cat: SkillCategoryFilter) => void;
  setTagFilter: (tag: string | null) => void;
  setSearchQuery: (q: string) => void;
  refresh: () => Promise<void>;
  saveSkill: (preset: Skill) => Promise<Skill | null>;
  deleteSkill: (skillId: string) => Promise<boolean>;
  importFromText: (rawText: string) => Promise<number | null>;
}

export const useSkillsStore = createResourceStore<SkillsStoreFields>(({ set, get, runLoad, runSave }) => ({
  categoryFilter: "all",
  tagFilter: null,
  searchQuery: "",
  setCategoryFilter: (categoryFilter) => set({ categoryFilter }),
  setTagFilter: (tagFilter) => set({ tagFilter }),
  setSearchQuery: (searchQuery) => set({ searchQuery }),

  refresh: () =>
    runLoad(async () => {
      await useSkillsCatalog.getState().refresh();
    }),

  saveSkill: (preset) =>
    runSave(async () => {
      const saved = await ipc.saveSkill({ ...preset, updatedAt: new Date().toISOString() });
      useSkillsCatalog.getState().upsert(saved);
      return { result: saved, notice: "saved" };
    }, null),

  deleteSkill: (skillId) =>
    runSave(async () => {
      const ok = await ipc.deleteSkill(skillId);
      if (ok) useSkillsCatalog.getState().remove(skillId);
      return { result: ok, notice: ok ? "deleted" : null };
    }, false),

  importFromText: async (rawText) => {
    const parsed = parseImportedSkills(rawText);
    if (!parsed.ok) {
      set({ error: parsed.error, notice: null });
      return null;
    }
    return runSave(async () => {
      const imported = await ipc.importSkills(parsed.skills);
      await get().refresh();
      return { result: imported.length, notice: `imported:${imported.length}` };
    }, null);
  },
}));

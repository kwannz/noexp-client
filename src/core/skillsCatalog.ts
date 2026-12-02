/**
 * Single Source of Truth (GOV-019):
 * Sole owner of the loaded skills list. The composer, the Skills drawer, tasks
 * and schedules all read `skills` from here, so a skill saved or deleted in one
 * place is visible everywhere without another fetch. `refresh` rejects on
 * failure; each caller reports the error in its own surface.
 */
import { create } from "zustand";
import type { Skill } from "@/core/bindings";
import { ipc } from "@/core/transport";

interface SkillsCatalogState {
  skills: Skill[];
  refresh: () => Promise<Skill[]>;
  upsert: (skill: Skill) => void;
  remove: (skillId: string) => void;
}

export const useSkillsCatalog = create<SkillsCatalogState>((set) => ({
  skills: [],

  refresh: async () => {
    const skills = await ipc.listSkills();
    set({ skills });
    return skills;
  },

  upsert: (skill) =>
    set((state) => ({
      skills: [skill, ...state.skills.filter((s) => s.id !== skill.id)],
    })),

  remove: (skillId) =>
    set((state) => ({
      skills: state.skills.filter((s) => s.id !== skillId),
    })),
}));

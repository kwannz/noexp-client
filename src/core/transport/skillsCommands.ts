import type { Conversation, Skill } from "@/core/bindings";
import type { CommandInvoker } from "@/core/transport/types";

export function createSkillsTransport(callCommand: CommandInvoker) {
  return {
    async saveSkill(skill: Skill): Promise<Skill> {
      return callCommand<Skill>({
        cmd: "save_skill",
        args: { skill },
      });
    },

    async deleteSkill(skillId: string): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "delete_skill",
        args: { skillId },
      });
    },

    async exportSkills(): Promise<Skill[]> {
      return callCommand<Skill[]>({ cmd: "export_skills" });
    },

    async importSkills(
      skills: Skill[],
    ): Promise<Skill[]> {
      return callCommand<Skill[]>({
        cmd: "import_skills",
        args: { skills },
      });
    },

    async updateConversationTags(
      conversationId: string,
      tags: string[],
    ): Promise<Conversation> {
      return callCommand<Conversation>({
        cmd: "update_conversation_tags",
        args: { conversationId, tags },
      });
    },
  };
}

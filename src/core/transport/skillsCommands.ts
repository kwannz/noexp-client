import type { Conversation, Skill } from "@/core/bindings";
import type {
  CommandArgs as Args,
  CommandInvoker,
} from "@/core/transport/types";

export function createSkillsTransport(callCommand: CommandInvoker) {
  return {
    async saveSkill(skill: Args<"save_skill">["skill"]): Promise<Skill> {
      return callCommand<Skill>({
        cmd: "save_skill",
        args: { skill },
      });
    },

    async deleteSkill(skillId: Args<"delete_skill">["skillId"]): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "delete_skill",
        args: { skillId },
      });
    },

    async exportSkills(): Promise<Skill[]> {
      return callCommand<Skill[]>({ cmd: "export_skills" });
    },

    async importSkills(
      skills: Args<"import_skills">["skills"],
    ): Promise<Skill[]> {
      return callCommand<Skill[]>({
        cmd: "import_skills",
        args: { skills },
      });
    },

    async updateConversationTags(
      conversationId: Args<"update_conversation_tags">["conversationId"],
      tags: Args<"update_conversation_tags">["tags"],
    ): Promise<Conversation> {
      return callCommand<Conversation>({
        cmd: "update_conversation_tags",
        args: { conversationId, tags },
      });
    },
  };
}

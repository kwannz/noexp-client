import type { Conversation, ScenarioPreset } from "@/core/bindings";
import type { CommandInvoker } from "@/core/transport/types";

export function createSkillsTransport(callCommand: CommandInvoker) {
  return {
    async saveSkillPreset(preset: ScenarioPreset): Promise<ScenarioPreset> {
      return callCommand<ScenarioPreset>({
        cmd: "save_skill_preset",
        args: { preset },
      });
    },

    async deleteSkillPreset(presetId: string): Promise<boolean> {
      return callCommand<boolean>({
        cmd: "delete_skill_preset",
        args: { presetId },
      });
    },

    async exportSkillPresets(): Promise<ScenarioPreset[]> {
      return callCommand<ScenarioPreset[]>({ cmd: "export_skill_presets" });
    },

    async importSkillPresets(
      presets: ScenarioPreset[],
    ): Promise<ScenarioPreset[]> {
      return callCommand<ScenarioPreset[]>({
        cmd: "import_skill_presets",
        args: { presets },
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

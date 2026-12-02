import type { GroupBot, GroupMessageRequest, GroupRoundStarted } from "@/core/bindings";
import type { CommandInvoker } from "@/core/transport/types";

/** GC-01 group chat commands. */
export function createGroupTransport(callCommand: CommandInvoker) {
  return {
    async listGroupBots(conversationId: string): Promise<GroupBot[]> {
      return callCommand<GroupBot[]>({ cmd: "list_group_bots", args: { conversationId } });
    },
    async saveGroupBots(conversationId: string, bots: GroupBot[]): Promise<GroupBot[]> {
      return callCommand<GroupBot[]>({ cmd: "save_group_bots", args: { conversationId, bots } });
    },
    async sendGroupMessage(req: GroupMessageRequest): Promise<GroupRoundStarted> {
      return callCommand<GroupRoundStarted>({ cmd: "send_group_message", args: { req } });
    },
    async cancelGroupRound(roundId: string): Promise<boolean> {
      return callCommand<boolean>({ cmd: "cancel_group_round", args: { roundId } });
    },
  };
}

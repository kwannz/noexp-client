import type {
  MessageQueueSnapshot,
  QueuedMessage,
} from "@/core/bindings";
import type {
  CommandArgs as Args,
  CommandInvoker,
  CommandParams,
} from "@/core/transport/types";

export function createQueueTransport(callCommand: CommandInvoker) {
  return {
    async listQueuedMessages(
      conversationId: Args<"list_queued_messages">["conversationId"],
    ): Promise<MessageQueueSnapshot> {
      return callCommand({ cmd: "list_queued_messages", args: { conversationId } });
    },

    async enqueueMessage(
      params: CommandParams<"enqueue_message", "attachments">,
    ): Promise<QueuedMessage> {
      const attachments = params.attachments ?? [];
      return callCommand({
        cmd: "enqueue_message",
        args: { conversationId: params.conversationId, content: params.content, attachments },
      });
    },

    async updateQueuedMessage(params: Args<"update_queued_message">): Promise<QueuedMessage> {
      return callCommand({
        cmd: "update_queued_message",
        args: { messageId: params.messageId, content: params.content },
      });
    },

    async deleteQueuedMessage(
      messageId: Args<"delete_queued_message">["messageId"],
    ): Promise<boolean> {
      return callCommand({ cmd: "delete_queued_message", args: { messageId } });
    },

    async resumeMessageQueue(
      conversationId: Args<"resume_message_queue">["conversationId"],
    ): Promise<MessageQueueSnapshot> {
      return callCommand({ cmd: "resume_message_queue", args: { conversationId } });
    },

    /** The command answers with untyped JSON (`unknown` in `CommandResultMap`) that no caller reads. */
    async injectRunMessage(params: Args<"inject_run_message">): Promise<void> {
      await callCommand({
        cmd: "inject_run_message",
        args: {
          conversationId: params.conversationId,
          runId: params.runId ?? null,
          content: params.content,
          queuedMessageId: params.queuedMessageId ?? null,
        },
      });
    },
  };
}

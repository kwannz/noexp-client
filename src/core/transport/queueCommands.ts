import type {
  MessageQueueSnapshot,
  QueuedMessage,
} from "@/core/bindings";
import type {
  CommandArgs as Args,
  CommandInvoker,
  CommandParams,
} from "@/core/transport/types";

export interface InjectRunMessageResult {
  mode: "queued_into_active_run" | "started_new_run";
  runId: string;
  assistantMessageId?: string;
}

export function createQueueTransport(callCommand: CommandInvoker) {
  return {
    async listQueuedMessages(
      conversationId: Args<"list_queued_messages">["conversationId"],
    ): Promise<MessageQueueSnapshot> {
      return callCommand<MessageQueueSnapshot>(
        { cmd: "list_queued_messages", args: { conversationId } },
        { conversation_id: conversationId },
      );
    },

    async enqueueMessage(
      params: CommandParams<"enqueue_message", "attachments">,
    ): Promise<QueuedMessage> {
      const attachments = params.attachments ?? [];
      return callCommand<QueuedMessage>(
        {
          cmd: "enqueue_message",
          args: {
            conversationId: params.conversationId,
            content: params.content,
            attachments,
          },
        },
        {
          conversation_id: params.conversationId,
          content: params.content,
          attachments,
        },
      );
    },

    async updateQueuedMessage(params: Args<"update_queued_message">): Promise<QueuedMessage> {
      return callCommand<QueuedMessage>(
        {
          cmd: "update_queued_message",
          args: { messageId: params.messageId, content: params.content },
        },
        { message_id: params.messageId, content: params.content },
      );
    },

    async deleteQueuedMessage(
      messageId: Args<"delete_queued_message">["messageId"],
    ): Promise<boolean> {
      return callCommand<boolean>(
        { cmd: "delete_queued_message", args: { messageId } },
        { message_id: messageId },
      );
    },

    async resumeMessageQueue(
      conversationId: Args<"resume_message_queue">["conversationId"],
    ): Promise<MessageQueueSnapshot> {
      return callCommand<MessageQueueSnapshot>(
        { cmd: "resume_message_queue", args: { conversationId } },
        { conversation_id: conversationId },
      );
    },

    async injectRunMessage(params: Args<"inject_run_message">): Promise<InjectRunMessageResult> {
      return callCommand<InjectRunMessageResult>(
        {
          cmd: "inject_run_message",
          args: {
            conversationId: params.conversationId,
            runId: params.runId ?? null,
            content: params.content,
            queuedMessageId: params.queuedMessageId ?? null,
          },
        },
        {
          conversation_id: params.conversationId,
          run_id: params.runId ?? null,
          content: params.content,
          queued_message_id: params.queuedMessageId ?? null,
        },
      );
    },
  };
}

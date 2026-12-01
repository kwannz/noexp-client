import type {
  Attachment,
  MessageQueueSnapshot,
  QueuedMessage,
} from "@/core/bindings";
import type { CommandInvoker } from "@/core/transport/types";

export interface InjectRunMessageResult {
  mode: "queued_into_active_run" | "started_new_run";
  runId: string;
  assistantMessageId?: string;
}

export function createQueueTransport(callCommand: CommandInvoker) {
  return {
    async listQueuedMessages(
      conversationId: string,
    ): Promise<MessageQueueSnapshot> {
      return callCommand<MessageQueueSnapshot>(
        { cmd: "list_queued_messages", args: { conversationId } },
        { conversation_id: conversationId },
      );
    },

    async enqueueMessage(params: {
      conversationId: string;
      content: string;
      attachments?: Attachment[];
    }): Promise<QueuedMessage> {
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

    async updateQueuedMessage(params: {
      messageId: string;
      content: string;
    }): Promise<QueuedMessage> {
      return callCommand<QueuedMessage>(
        {
          cmd: "update_queued_message",
          args: { messageId: params.messageId, content: params.content },
        },
        { message_id: params.messageId, content: params.content },
      );
    },

    async deleteQueuedMessage(messageId: string): Promise<boolean> {
      return callCommand<boolean>(
        { cmd: "delete_queued_message", args: { messageId } },
        { message_id: messageId },
      );
    },

    async resumeMessageQueue(
      conversationId: string,
    ): Promise<MessageQueueSnapshot> {
      return callCommand<MessageQueueSnapshot>(
        { cmd: "resume_message_queue", args: { conversationId } },
        { conversation_id: conversationId },
      );
    },

    async injectRunMessage(params: {
      conversationId: string;
      runId?: string | null;
      content: string;
      queuedMessageId?: string | null;
    }): Promise<InjectRunMessageResult> {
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

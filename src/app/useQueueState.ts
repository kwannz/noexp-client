/**
 * 职责：当前会话排队消息快照同步、事件订阅与增删改/恢复/中途注入动作封装。
 * 边界与依赖：位于 `src/app/` 组装层，依赖 `@/core/transport`、`@/core/errors` 与 `@/core/log`。
 * 核心不变量/约束：切换会话时立即取消在途拉取与事件回调，防止跨会话串写队列状态。
 */
import { useCallback, useEffect, useState } from "react";
import type { Attachment, MessageQueueSnapshot, PiQueueDeliveryMode, QueuedMessage } from "@/core/bindings";
import type { ShowToast } from "@/core/errors";
import { logWarn } from "@/core/log";
import { ipc } from "@/core/transport";

interface UseQueueStateOptions {
  activeConvId: string | null;
  activeRunId: string | null;
  showToast: ShowToast;
}

export function useQueueState({ activeConvId, activeRunId, showToast }: UseQueueStateOptions) {
  const [queue, setQueue] = useState<MessageQueueSnapshot | null>(null);

  useEffect(() => {
    if (!activeConvId) {
      setQueue(null);
      return;
    }
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    void ipc.listQueuedMessages(activeConvId)
      .then((snap) => { if (!cancelled) setQueue(snap); })
      .catch((err) => logWarn("queue", "load_queued_messages_failed", err));
    void ipc.listen("queue:updated", (snap) => {
      if (!cancelled && snap.conversationId === activeConvId) setQueue(snap);
    })
      .then((fn) => { if (cancelled) fn(); else unlisten = fn; })
      .catch((err) => logWarn("queue", "subscribe_queue_updated_failed", err));
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [activeConvId]);

  const mutate = useCallback(async (work: () => Promise<unknown>, refresh = true): Promise<boolean> => {
    try {
      await work();
      if (refresh && activeConvId) setQueue(await ipc.listQueuedMessages(activeConvId));
      return true;
    } catch (err) {
      showToast(err, "error");
      return false;
    }
  }, [activeConvId, showToast]);

  const handleEnqueue = useCallback(async (content: string, attachments: Attachment[]): Promise<boolean> => {
    const trimmed = content.trim();
    if (!activeConvId || (!trimmed && attachments.length === 0)) return false;
    return mutate(() => ipc.enqueueMessage({ conversationId: activeConvId, content: trimmed, attachments }));
  }, [activeConvId, mutate]);

  const handleUpdateQueued = useCallback(async (messageId: string, content: string) => {
    await mutate(() => ipc.updateQueuedMessage({ messageId, content }));
  }, [mutate]);

  const handleDeleteQueued = useCallback(async (messageId: string) => {
    await mutate(() => ipc.deleteQueuedMessage(messageId));
  }, [mutate]);

  const handleResumeQueue = useCallback(async () => {
    if (activeConvId) await mutate(async () => setQueue(await ipc.resumeMessageQueue(activeConvId)), false);
  }, [activeConvId, mutate]);

  const handleClearQueue = useCallback(async (): Promise<string[]> => {
    if (!activeConvId) return [];
    try {
      const res = await ipc.clearRunQueue(activeConvId);
      setQueue(await ipc.listQueuedMessages(activeConvId));
      return res.restoredMessages;
    } catch (err) {
      showToast(err, "error");
      return [];
    }
  }, [activeConvId, showToast]);

  const handleInjectQueuedItem = useCallback(async (item: QueuedMessage) => {
    if (!activeConvId) return;
    await mutate(() => ipc.injectRunMessage({ conversationId: activeConvId, runId: activeRunId, content: item.content, queuedMessageId: item.id, deliveryMode: "steer" }));
  }, [activeConvId, activeRunId, mutate]);

  const handleInjectDraft = useCallback(async (content: string, deliveryMode: PiQueueDeliveryMode = "steer"): Promise<boolean> => {
    const trimmed = content.trim();
    if (!activeConvId || !trimmed) return false;
    return mutate(() => ipc.injectRunMessage({ conversationId: activeConvId, runId: activeRunId, content: trimmed, queuedMessageId: null, deliveryMode }));
  }, [activeConvId, activeRunId, mutate]);

  return {
    queue,
    handleEnqueue,
    handleUpdateQueued,
    handleDeleteQueued,
    handleResumeQueue,
    handleClearQueue,
    handleInjectQueuedItem,
    handleInjectDraft,
  };
}

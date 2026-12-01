import { useCallback, useEffect, useState } from "react";
import type {
  Attachment,
  MessageQueueSnapshot,
  QueuedMessage,
} from "@/core/bindings";
import { ipc } from "@/core/transport";
import { extractErrorMessage } from "@/ui/utils";

interface UseQueueStateOptions {
  activeConvId: string | null;
  activeRunId: string | null;
  showToast: (
    text: string,
    kind?: "info" | "error",
    meta?: { err?: unknown; runId?: string | null },
  ) => void;
}

export function useQueueState({
  activeConvId,
  activeRunId,
  showToast,
}: UseQueueStateOptions) {
  const [queue, setQueue] = useState<MessageQueueSnapshot | null>(null);

  useEffect(() => {
    if (!activeConvId) {
      setQueue(null);
      return;
    }
    let cancelled = false;
    void ipc
      .listQueuedMessages(activeConvId)
      .then((snap) => {
        if (!cancelled) setQueue(snap);
      })
      .catch((err) => {
        console.warn("[noexp/queue] failed to load queued messages:", err);
      });
    return () => {
      cancelled = true;
    };
  }, [activeConvId]);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let cancelled = false;
    void ipc
      .listen("queue:updated", (snap) => {
        if (!cancelled && snap.conversationId === activeConvId) {
          setQueue(snap);
        }
      })
      .then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch((err) => {
        console.warn("[noexp/queue] failed to subscribe queue:updated:", err);
      });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [activeConvId]);

  const handleEnqueue = useCallback(
    async (content: string, attachments: Attachment[]): Promise<boolean> => {
      if (!activeConvId) return false;
      const trimmed = content.trim();
      if (!trimmed && attachments.length === 0) return false;
      try {
        await ipc.enqueueMessage({
          conversationId: activeConvId,
          content: trimmed,
          attachments,
        });
        const snap = await ipc.listQueuedMessages(activeConvId);
        setQueue(snap);
        return true;
      } catch (err) {
        showToast(extractErrorMessage(err), "error", { err });
        return false;
      }
    },
    [activeConvId, showToast],
  );

  const handleUpdateQueued = useCallback(
    async (messageId: string, content: string) => {
      try {
        await ipc.updateQueuedMessage({ messageId, content });
        if (activeConvId) {
          setQueue(await ipc.listQueuedMessages(activeConvId));
        }
      } catch (err) {
        showToast(extractErrorMessage(err), "error", { err });
      }
    },
    [activeConvId, showToast],
  );

  const handleDeleteQueued = useCallback(
    async (messageId: string) => {
      try {
        await ipc.deleteQueuedMessage(messageId);
        if (activeConvId) {
          setQueue(await ipc.listQueuedMessages(activeConvId));
        }
      } catch (err) {
        showToast(extractErrorMessage(err), "error", { err });
      }
    },
    [activeConvId, showToast],
  );

  const handleResumeQueue = useCallback(async () => {
    if (!activeConvId) return;
    try {
      const snap = await ipc.resumeMessageQueue(activeConvId);
      setQueue(snap);
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    }
  }, [activeConvId, showToast]);

  const handleClearQueue = useCallback(async () => {
    if (!activeConvId || !queue) return;
    const pending = queue.items.filter((i) => i.status === "pending");
    try {
      for (const item of pending) {
        await ipc.deleteQueuedMessage(item.id);
      }
      setQueue(await ipc.listQueuedMessages(activeConvId));
    } catch (err) {
      showToast(extractErrorMessage(err), "error", { err });
    }
  }, [activeConvId, queue, showToast]);

  const handleInjectQueuedItem = useCallback(
    async (item: QueuedMessage) => {
      if (!activeConvId) return;
      try {
        await ipc.injectRunMessage({
          conversationId: activeConvId,
          runId: activeRunId,
          content: item.content,
          queuedMessageId: item.id,
        });
        setQueue(await ipc.listQueuedMessages(activeConvId));
      } catch (err) {
        showToast(extractErrorMessage(err), "error", { err });
      }
    },
    [activeConvId, activeRunId, showToast],
  );

  const handleInjectDraft = useCallback(
    async (content: string): Promise<boolean> => {
      if (!activeConvId) return false;
      const trimmed = content.trim();
      if (!trimmed) return false;
      try {
        await ipc.injectRunMessage({
          conversationId: activeConvId,
          runId: activeRunId,
          content: trimmed,
          queuedMessageId: null,
        });
        return true;
      } catch (err) {
        showToast(extractErrorMessage(err), "error", { err });
        return false;
      }
    },
    [activeConvId, activeRunId, showToast],
  );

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

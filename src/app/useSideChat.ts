import { useEffect, useRef, useState } from "react";
import type { Conversation } from "@/core/bindings";
import { useLayoutStore } from "@/core/layoutStore";
import { getActiveRunIdForConversation } from "@/core/runStore";
import { refreshOpenChatTree } from "@/app/refreshChatTree";
import { useConversationList } from "@/app/conversationList";
import { ipc } from "@/core/transport";
import { useChatStore } from "@/features/chat/store";
import { extractErrorMessage } from "@/ui/utils";

export function useSideChat(
  parentId: string | null,
  showError: (message: string, kind: "error", details: { err: unknown }) => void,
) {
  const [selection, setSelection] = useState<{ parentId: string; id: string; children: Conversation[] } | null>(null);
  const [pendingOwner, setPendingOwner] = useState<string | null>(null);
  const parent = useRef(parentId);
  parent.current = parentId;
  const intent = useRef(0);
  const pending = useRef<string | null>(null);
  const current = selection?.parentId === parentId ? selection : null;

  useEffect(() => {
    if (selection && selection.parentId !== parentId) setSelection(null);
  }, [parentId, selection]);

  async function open(options: { messageId?: string; childId?: string; create?: boolean } = {}) {
    if (!parentId) return;
    const layout = useLayoutStore.getState();
    if (!current && !layout.splitOpen) layout.setSplitOpen(true);
    layout.setNarrowActivePane("side");
    if (pending.current === parentId) return;
    const request = ++intent.current;
    pending.current = parentId;
    setPendingOwner(parentId);
    try {
      const conversations = await useConversationList.getState().listAll();
      if (intent.current !== request || parent.current !== parentId) return;
      const children = conversations.filter((c) => c.parentConversationId === parentId);
      const existing = !options.create && (options.childId
        ? children.find((c) => c.id === options.childId)
        : options.messageId ? children.find((c) => c.forkMessageId === options.messageId) : children.find((c) => c.id === current?.id) ?? children[0]);
      if (options.childId && !existing) {
        setSelection((old) => old?.parentId === parentId ? { ...old, children } : old);
        return;
      }
      const child = existing || await ipc.forkConversation({ conversationId: parentId, fromMessageId: options.messageId });
      const cached = useChatStore.getState().trees[child.id];
      const view = cached && getActiveRunIdForConversation(child.id) ? cached
        : cached ? await refreshOpenChatTree(child.id) : await ipc.getConversationTree(child.id);
      if (!view) return;
      if (intent.current !== request || parent.current !== parentId) return;
      useChatStore.getState().updateTree(view, child.id);
      setSelection({ parentId, id: child.id, children: existing ? children : [child, ...children] });
    } catch (err) {
      if (intent.current === request && parent.current === parentId) showError(extractErrorMessage(err), "error", { err });
    } finally {
      if (request === intent.current) {
        pending.current = null;
        setPendingOwner(null);
      }
    }
  }

  function close() {
    intent.current += 1;
    pending.current = null;
    setPendingOwner(null);
    setSelection(null);
    if (useLayoutStore.getState().narrowActivePane === "side") useLayoutStore.getState().setNarrowActivePane("chat");
  }

  return { current, isOpening: pendingOwner !== null && pendingOwner === parentId, open, close };
}

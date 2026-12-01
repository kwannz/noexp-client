import type { ConversationTreeView } from "@/core/bindings";
import { ipc } from "@/core/transport";
import { useChatStore } from "@/features/chat/store";

const refreshing = new Map<string, Promise<ConversationTreeView | null>>();

export function refreshOpenChatTree(id: string): Promise<ConversationTreeView | null> {
  const existing = refreshing.get(id);
  if (existing) return existing;
  const request = (async () => {
    let previous = useChatStore.getState().trees[id];
    while (previous) {
      const view = await ipc.getConversationTree(id);
      const current = useChatStore.getState().trees[id];
      if (current === previous) {
        useChatStore.getState().updateTree(view, id);
        return view;
      }
      previous = current;
    }
    return null;
  })().finally(() => refreshing.delete(id));
  refreshing.set(id, request);
  return request;
}

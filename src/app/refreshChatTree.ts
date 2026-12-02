import type { ConversationTreeView } from "@/core/bindings";
import { ipc } from "@/core/transport";
import { useChatStore } from "@/features/chat/store";

const refreshing = new Map<string, {
  promise: Promise<ConversationTreeView | null>;
  requestAgain: () => void;
}>();

export function refreshOpenChatTree(id: string): Promise<ConversationTreeView | null> {
  const existing = refreshing.get(id);
  if (existing) {
    existing.requestAgain();
    return existing.promise;
  }
  let requestedAgain = false;
  const request = (async () => {
    let previous = useChatStore.getState().trees[id];
    while (previous) {
      requestedAgain = false;
      const view = await ipc.getConversationTree(id);
      const current = useChatStore.getState().trees[id];
      // A later refresh (especially run:done) must read after that event, not publish
      // the older in-flight snapshot. Coalesce callers onto the final fresh read.
      if (!requestedAgain && current === previous) {
        useChatStore.getState().updateTree(view, id);
        return view;
      }
      previous = current;
    }
    return null;
  })().finally(() => refreshing.delete(id));
  refreshing.set(id, { promise: request, requestAgain: () => { requestedAgain = true; } });
  return request;
}

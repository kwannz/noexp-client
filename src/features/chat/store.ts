import type { ConversationTreeView } from "@/core/bindings";

/**
 * Returns true when the currently open conversation is already empty and has
 * the same preset as requested, so pressing New Chat focuses the composer
 * instead of spawning duplicate empty threads (U-07).
 */
export function shouldReuseEmptyConversation(
  treeView: Pick<ConversationTreeView, "conversation" | "activePath" | "nodes"> | null,
  requestedPresetId: string | null,
): boolean {
  if (!treeView) return false;
  if (treeView.activePath.length > 0) return false;
  if (Object.keys(treeView.nodes).length > 0) return false;
  return (treeView.conversation.presetId ?? null) === (requestedPresetId ?? null);
}

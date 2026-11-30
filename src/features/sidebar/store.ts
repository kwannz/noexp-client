export type PostDeleteAction =
  | { type: "keep-active" }
  | { type: "select"; conversationId: string }
  | { type: "clear-active" }
  | { type: "create-new" };

/**
 * Decides what active conversation to show after deleting a conversation.
 * When a search filter is active and the last matching result is removed,
 * we never auto-create a spurious new conversation (D-06).
 */
export function resolvePostDeleteAction(params: {
  deletedId: string;
  activeConvId: string | null;
  searchQuery: string;
  remainingInCurrentView: ReadonlyArray<{ id: string }>;
  remainingUnfiltered?: ReadonlyArray<{ id: string }>;
}): PostDeleteAction {
  if (params.activeConvId !== params.deletedId) {
    return { type: "keep-active" };
  }
  if (params.remainingInCurrentView.length > 0) {
    return {
      type: "select",
      conversationId: params.remainingInCurrentView[0].id,
    };
  }
  if (params.searchQuery.trim().length > 0) {
    if (params.remainingUnfiltered && params.remainingUnfiltered.length > 0) {
      return {
        type: "select",
        conversationId: params.remainingUnfiltered[0].id,
      };
    }
    return { type: "clear-active" };
  }
  return { type: "create-new" };
}

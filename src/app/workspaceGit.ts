import { useWorkspaceStore } from "@/features/workspace/store";

/**
 * WS-01: "Initialize Git" exists once, as the workspace store's `initGit` (which also refreshes
 * the workspace status). Panels in other features receive this function as a prop; it rejects
 * with the recorded failure so each panel can show it where the user clicked.
 */
export async function initWorkspaceGit(conversationId: string): Promise<void> {
  if (await useWorkspaceStore.getState().initGit(conversationId)) return;
  throw useWorkspaceStore.getState().byConversation[conversationId]?.error;
}

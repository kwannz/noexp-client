import type { ConversationTreeView, StoredChatDraft } from "@/core/bindings";
import { parseAppError } from "@/core/errors";

/** The two commands the composer uses to keep its unsent text in the database. */
export interface DraftTransport {
  saveConversationDraft(args: { conversationId: string; text: string; expectedRevision: number }): Promise<StoredChatDraft>;
  getConversationTree(conversationId: string): Promise<Pick<ConversationTreeView, "draft">>;
}

export interface DraftSaveResult {
  saved: StoredChatDraft;
  /** True when another window had saved a different draft that this save replaced. */
  replacedOtherEdit: boolean;
}

const DRAFT_REVISION_CONFLICT = "STO-409";

/**
 * Saves `text` as the conversation's draft on top of the last revision this window
 * knows. When another window saved in between, the stored revision has moved on: the
 * text the user is looking at here is kept (re-saved on the newer revision) and the
 * result says so, so the caller can tell the user.
 */
export async function saveDraftText(
  transport: DraftTransport,
  conversationId: string,
  text: string,
  known: StoredChatDraft,
): Promise<DraftSaveResult> {
  if (text === known.text) return { saved: known, replacedOtherEdit: false };
  try {
    const saved = await transport.saveConversationDraft({ conversationId, text, expectedRevision: known.revision });
    return { saved, replacedOtherEdit: false };
  } catch (err) {
    if (parseAppError(err).code !== DRAFT_REVISION_CONFLICT) throw err;
    const { draft: latest } = await transport.getConversationTree(conversationId);
    const saved = await transport.saveConversationDraft({ conversationId, text, expectedRevision: latest.revision });
    return { saved, replacedOtherEdit: latest.text !== text };
  }
}

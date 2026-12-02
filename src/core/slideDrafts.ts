// CREAO-05: slide deck drafts kept on this device. A draft holds conversation content (a whole reply
// can become a deck), so it is keyed by the conversation and message it came from and removed when
// either of them no longer exists.
import { logWarn } from "@/core/log";

const PREFIX = "noexp-slides:";

export type SlideTheme = "paper" | "ink";
export interface SlideDraft { source: string; theme: SlideTheme }
/** The conversation message a deck was opened from. */
export interface SlideDraftOwner { conversationId: string; messageId: string }

export function slideDraftKey(owner: SlideDraftOwner, artifactId: string) {
  return `${PREFIX}${encodeURIComponent(owner.conversationId)}/${encodeURIComponent(owner.messageId)}/${encodeURIComponent(artifactId)}`;
}

export function readSlideDraft(key: string): SlideDraft | null {
  const saved = localStorage.getItem(key);
  if (saved === null) return null;
  const doc = JSON.parse(saved) as Partial<SlideDraft>;
  if (typeof doc.source !== "string") throw new Error("The stored slide draft has no outline");
  return { source: doc.source, theme: doc.theme === "ink" ? "ink" : "paper" };
}

export function writeSlideDraft(key: string, draft: SlideDraft) {
  localStorage.setItem(key, JSON.stringify(draft));
}

/**
 * Removes every draft whose owner `keep` rejects, and every key under the prefix that names no owner
 * (drafts written before they were keyed by conversation). Returns how many were removed.
 */
function removeDrafts(keep: (owner: SlideDraftOwner) => boolean): number {
  // A runtime without Web Storage (Node tests) cannot have written a draft.
  if (typeof localStorage === "undefined") return 0;
  const doomed: string[] = [];
  for (let i = 0; i < localStorage.length; i += 1) {
    const key = localStorage.key(i);
    if (!key?.startsWith(PREFIX)) continue;
    const parts = key.slice(PREFIX.length).split("/");
    if (parts.length !== 3) { doomed.push(key); continue; }
    if (!keep({ conversationId: decodeURIComponent(parts[0]), messageId: decodeURIComponent(parts[1]) })) doomed.push(key);
  }
  for (const key of doomed) localStorage.removeItem(key);
  return doomed.length;
}

/** Deletes the drafts of one deleted conversation. */
export function forgetConversationSlideDrafts(conversationId: string) {
  return removeDrafts((owner) => owner.conversationId !== conversationId);
}

/** Deletes the drafts of every conversation not in `live` (the full conversation list). */
export function keepSlideDraftsOf(live: Iterable<string>) {
  const ids = new Set(live);
  return removeDrafts((owner) => ids.has(owner.conversationId));
}

/**
 * Deletes a conversation's drafts whose message is no longer in its tree (for example after a
 * checkpoint rollback dropped those turns). `messageIds` must be the conversation's complete node set.
 * A failure is logged; it never fails the caller's tree load.
 */
export function keepSlideDraftsOfMessages(conversationId: string, messageIds: Iterable<string>) {
  const ids = new Set(messageIds);
  try {
    return removeDrafts((owner) => owner.conversationId !== conversationId || ids.has(owner.messageId));
  } catch (err) {
    logWarn("slides", "prune_drafts_failed", err);
    return 0;
  }
}

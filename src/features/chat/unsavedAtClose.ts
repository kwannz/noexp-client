import { logWarn } from "@/core/log";

/**
 * Which conversations were hidden or closed with unsent text whose save could not be
 * guaranteed to reach the server. Session storage outlives a reload of the same tab, which is
 * when the reloaded page needs it; only a fingerprint is kept, never the text itself.
 */
const STORAGE_KEY = "noexp-drafts-unsaved-at-close";

/** Length plus 32-bit FNV-1a of the UTF-16 code units: tells one text from another, holds none of it. */
function fingerprint(text: string): string {
  let hash = 0x811c9dc5;
  for (let index = 0; index < text.length; index += 1) {
    hash = Math.imul(hash ^ text.charCodeAt(index), 0x01000193) >>> 0;
  }
  return `${text.length}:${hash.toString(16)}`;
}

function read(): Record<string, string> {
  try {
    const raw = sessionStorage.getItem(STORAGE_KEY);
    return raw ? JSON.parse(raw) as Record<string, string> : {};
  } catch (err) {
    logWarn("chat", "draft_unsaved_at_close_unreadable", err);
    return {};
  }
}

function write(markers: Record<string, string>): void {
  try {
    if (Object.keys(markers).length) sessionStorage.setItem(STORAGE_KEY, JSON.stringify(markers));
    else sessionStorage.removeItem(STORAGE_KEY);
  } catch (err) {
    logWarn("chat", "draft_unsaved_at_close_unwritable", err);
  }
}

/** Records that `text` may not reach the server if the page is closing now. */
export function rememberUnsavedAtClose(conversationId: string, text: string): void {
  write({ ...read(), [conversationId]: fingerprint(text) });
}

/** Drops the record once nothing unsent is at risk, or once `savedText` is the recorded text. */
export function forgetUnsavedAtClose(conversationId: string, savedText?: string): void {
  const markers = read();
  const recorded = markers[conversationId];
  if (recorded === undefined || (savedText !== undefined && recorded !== fingerprint(savedText))) return;
  delete markers[conversationId];
  write(markers);
}

/**
 * Consumes the record when the conversation's draft is loaded: true when the text this tab had
 * when it was hidden or closed is not the stored one, so the user is told once.
 */
export function takeUnsavedAtClose(conversationId: string, storedText: string): boolean {
  const markers = read();
  const recorded = markers[conversationId];
  if (recorded === undefined) return false;
  delete markers[conversationId];
  write(markers);
  return recorded !== fingerprint(storedText);
}

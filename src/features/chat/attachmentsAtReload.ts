import { useEffect, useRef } from "react";
import { readTabValue, writeTabValue } from "@/core/tabStorage";

/**
 * CREAO-11: how many files each conversation's draft had attached in this tab. Attachments stay in the
 * page's memory and are never stored, so after a reload the composer can only say how many to attach
 * again. Only the count is kept: no names, sizes or contents.
 */
const KEY = "noexp-tab-draft-attachments";

function read(): Record<string, number> {
  const saved = readTabValue<Record<string, unknown>>(KEY);
  const counts: Record<string, number> = {};
  for (const [id, count] of Object.entries(saved ?? {})) {
    if (Number.isSafeInteger(count) && (count as number) > 0) counts[id] = count as number;
  }
  return counts;
}

function write(counts: Record<string, number>): boolean {
  return writeTabValue(KEY, Object.keys(counts).length ? counts : null);
}

/** Drops the counts of conversations that no longer exist. */
export function keepAttachmentCountsOf(ids: readonly string[]): void {
  const live = new Set(ids);
  const counts = read();
  const kept = Object.fromEntries(Object.entries(counts).filter(([id]) => live.has(id)));
  if (Object.keys(kept).length !== Object.keys(counts).length) write(kept);
}

/**
 * Keeps this tab's count of the conversation's attached files. When the conversation opens with none
 * attached but the tab remembers some, `onLost` gets how many must be attached again, once.
 * `onMemoryFailed` is called once when the tab cannot keep the count.
 */
export function useAttachmentsAtReload(
  conversationId: string | null,
  count: number,
  onLost: (count: number) => void,
  onMemoryFailed: () => void,
): void {
  const checked = useRef<string | null>(null);
  const failed = useRef(false);
  const handlers = useRef({ onLost, onMemoryFailed });
  handlers.current = { onLost, onMemoryFailed };
  useEffect(() => {
    if (!conversationId) return;
    const counts = read();
    if (checked.current !== conversationId) {
      checked.current = conversationId;
      const before = counts[conversationId] ?? 0;
      if (before > 0 && count === 0) handlers.current.onLost(before);
    }
    if ((counts[conversationId] ?? 0) === count) return;
    if (count > 0) counts[conversationId] = count;
    else delete counts[conversationId];
    if (write(counts) || failed.current) return;
    failed.current = true;
    handlers.current.onMemoryFailed();
  }, [conversationId, count]);
}

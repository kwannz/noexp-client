/**
 * Compaction in flight per conversation (CTX-UX-01), from the backend's `compaction:start` and
 * `compaction:end` events, and the `/compact [instructions]` Composer command (pi
 * `/compact` in `modes/interactive/interactive-mode.ts`).
 *
 * Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
 */
import { create } from "zustand";
import type { CompactionEndPayload, CompactionStartPayload } from "@/core/bindings";

/** `/compact` alone, or `/compact <instructions>` (pi: `text.slice(9).trim()`); `null` for any other text. */
export function parseCompactCommand(text: string): { instructions: string | null } | null {
  const trimmed = text.trim();
  if (trimmed === "/compact") return { instructions: null };
  const match = /^\/compact\s+([\s\S]*)$/.exec(trimmed);
  if (!match) return null;
  const instructions = match[1].trim();
  return { instructions: instructions || null };
}

interface CompactionStore {
  /** The compaction running in each conversation, as its start event announced it. */
  inFlight: Record<string, CompactionStartPayload>;
  start: (event: CompactionStartPayload) => void;
  end: (event: CompactionEndPayload) => void;
}

export const useCompactionStore = create<CompactionStore>((set) => ({
  inFlight: {},
  start: (event) => set((state) => ({ inFlight: { ...state.inFlight, [event.conversationId]: event } })),
  end: (event) =>
    set((state) => {
      if (!state.inFlight[event.conversationId]) return state;
      const next = { ...state.inFlight };
      delete next[event.conversationId];
      return { inFlight: next };
    }),
}));

/** The compaction running in `conversationId`, if any. */
export function selectCompaction(conversationId: string | null) {
  return (state: CompactionStore): CompactionStartPayload | null =>
    (conversationId ? state.inFlight[conversationId] : undefined) ?? null;
}

/**
 * A compaction the user can stop with `cancel_compaction`: one by hand, or the one after a run
 * (its run already ended). One inside a running reply stops with the reply.
 */
export function isCancellableCompaction(
  compaction: CompactionStartPayload | null,
  activeRunId: string | null,
): boolean {
  if (!compaction) return false;
  return compaction.reason === "manual" || !compaction.runId || compaction.runId !== activeRunId;
}

/**
 * Compaction in flight per conversation (CTX-UX-01), from the backend's `compaction:start` and
 * `compaction:end` events, and the `/compact [instructions]` Composer command (pi
 * `/compact` in `modes/interactive/interactive-mode.ts`).
 *
 * Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
 */
import { create } from "zustand";
import type { CompactionEndPayload, CompactionStartPayload } from "@/core/bindings";
import type { TranslationKey } from "@/core/i18n";

/**
 * Instructions for a compaction by hand, from `/compact <instructions>` or the compact button's
 * field: trimmed (pi `text.slice(9).trim()`), `null` when nothing is left.
 */
export function compactInstructions(text: string): string | null {
  return text.trim() || null;
}

/** `/compact` alone, or `/compact <instructions>`; `null` for any other text. */
export function parseCompactCommand(text: string): { instructions: string | null } | null {
  const trimmed = text.trim();
  if (trimmed === "/compact") return { instructions: null };
  const match = /^\/compact\s+([\s\S]*)$/.exec(trimmed);
  if (!match) return null;
  return { instructions: compactInstructions(match[1]) };
}

interface CompactionStore {
  /**
   * The compactions running in each conversation, oldest first, as their start events announced
   * them. More than one can run at once: the one after a run keeps going while the next run
   * compacts before its request.
   */
  inFlight: Record<string, CompactionStartPayload[]>;
  start: (event: CompactionStartPayload) => void;
  /** Removes the oldest running compaction with the end's run and reason; others stay. */
  end: (event: CompactionEndPayload) => void;
}

const NONE: CompactionStartPayload[] = [];

export const useCompactionStore = create<CompactionStore>((set) => ({
  inFlight: {},
  start: (event) =>
    set((state) => ({
      inFlight: {
        ...state.inFlight,
        [event.conversationId]: [...(state.inFlight[event.conversationId] ?? NONE), event],
      },
    })),
  end: (event) =>
    set((state) => {
      const running = state.inFlight[event.conversationId] ?? NONE;
      const index = running.findIndex(
        (start) => (start.runId ?? null) === (event.runId ?? null) && start.reason === event.reason,
      );
      if (index < 0) return state;
      const rest = running.filter((_, i) => i !== index);
      const next = { ...state.inFlight };
      if (rest.length > 0) next[event.conversationId] = rest;
      else delete next[event.conversationId];
      return { inFlight: next };
    }),
}));

/** The compactions running in `conversationId`, oldest first. */
export function selectCompactions(conversationId: string | null) {
  return (state: CompactionStore): CompactionStartPayload[] =>
    (conversationId ? state.inFlight[conversationId] : undefined) ?? NONE;
}

/** Whether `conversationId` is being compacted by hand; the backend starts no reply meanwhile (CTX-029). */
export function isCompactingByHand(
  state: Pick<CompactionStore, "inFlight">,
  conversationId: string,
): boolean {
  return (state.inFlight[conversationId] ?? NONE).some((start) => start.reason === "manual");
}

/** The backend refused a reply because a compaction by hand had begun. */
const REPLY_WHILE_COMPACTING_CODE = "CTX-029";

/**
 * Whether a Composer send waits in the message queue until the compaction by hand ends (pi
 * `queueCompactionMessage`, sent by `flushCompactionQueue`): while one runs, or when the
 * backend refused the send (`refusedCode`) because one had just begun.
 */
export function queuesForCompaction(compactingByHand: boolean, refusedCode: string | null = null): boolean {
  return compactingByHand || refusedCode === REPLY_WHILE_COMPACTING_CODE;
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

/** `AppError::Cancelled`. */
const CANCELLED_CODE = "RUN-499";
/** Every message is among the ones compaction keeps. */
const NOTHING_TO_COMPACT_CODE = "CTX-026";

/**
 * The notice for a compaction by hand that ended with error `code`: stopped and nothing to compact
 * are outcomes, not errors; `null` sends the error to the error toast.
 */
export function manualCompactionErrorToast(
  code: string,
): "toast.compactionCancelled" | "toast.compactionNothing" | null {
  if (code === CANCELLED_CODE) return "toast.compactionCancelled";
  if (code === NOTHING_TO_COMPACT_CODE) return "toast.compactionNothing";
  return null;
}

export interface CompactionEndEffects {
  toast: { key: TranslationKey; params?: Record<string, string> } | null;
  /** Read the tree again: its budget and segments changed and no streaming reply will. */
  resync: boolean;
}

/**
 * What `compaction:end` of an automatic compaction shows. `runStreaming`: its run is the reply
 * still streaming in the conversation. Compacting by hand reports where it was asked for, and
 * automatic failures already arrive as run notices.
 */
export function automaticCompactionEndEffects(
  event: CompactionEndPayload,
  runStreaming: boolean,
): CompactionEndEffects {
  if (event.reason === "manual") return { toast: null, resync: false };
  if (event.outcome === "cancelled") {
    // Stopping the compaction after a reply; stopping a running reply is reported by the run.
    return { toast: runStreaming ? null : { key: "toast.compactionCancelled" }, resync: false };
  }
  if (event.outcome !== "compacted") return { toast: null, resync: false };
  const overflow = event.reason === "overflow";
  if (event.savedTokens == null) {
    const key: TranslationKey = overflow
      ? "toast.compactionOverflowDoneUnknown"
      : "toast.compactionAutoDoneUnknown";
    return { toast: { key }, resync: !runStreaming };
  }
  const key: TranslationKey = overflow ? "toast.compactionOverflowDone" : "toast.compactionAutoDone";
  return { toast: { key, params: { saved: event.savedTokens.toLocaleString() } }, resync: !runStreaming };
}

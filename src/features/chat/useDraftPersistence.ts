import { useEffect, useRef } from "react";
import { parseAppError } from "@/core/errors";
import { logError, logWarn } from "@/core/log";
import { ipc } from "@/core/transport";
import { commandBodyBytes, KEEPALIVE_BODY_LIMIT_BYTES } from "@/core/transport/keepalive";
import type { StoredChatDraft } from "@/core/bindings";
import { saveDraftText, type DraftTransport } from "@/features/chat/draftPersistence";
import { selectChatDraft, useChatStore } from "@/features/chat/store";
import { forgetUnsavedAtClose, rememberUnsavedAtClose, takeUnsavedAtClose } from "@/features/chat/unsavedAtClose";

const SAVE_DELAY_MS = 500;
/** One save at a time per conversation, so each save starts from the revision the previous one returned. */
const saveChains = new Map<string, Promise<void>>();
/** How many saves each conversation has queued or on the wire. */
const pendingSaves = new Map<string, number>();
/** Body bytes of this page's draft saves sent as keepalive requests and not yet answered. */
let keepaliveBytesInFlight = 0;
/** The regular saves the composer sends while the page stays open. */
const liveTransport: DraftTransport = {
  saveConversationDraft: (args) => ipc.saveConversationDraft(args),
  getConversationTree: (conversationId) => ipc.getConversationTree(conversationId),
};
/** The last save a hidden or unloading page sends; the request outlives the page. */
const unloadTransport: DraftTransport = {
  saveConversationDraft: (args) => ipc.saveConversationDraft(args, { keepalive: true }),
  getConversationTree: (conversationId) => ipc.getConversationTree(conversationId),
};

interface DraftPersistenceHandlers {
  onReplacedOtherEdit: () => void;
  onSaveFailed: (err: unknown) => void;
  /** The text this tab had when it was last hidden or closed did not reach the server. */
  onUnsavedAtClose: () => void;
}

/**
 * The keepalive body size of a save of `text`, counted with the largest revision so it also
 * covers the retry a revision conflict sends.
 */
function keepaliveBytes(conversationId: string, text: string): number {
  return commandBodyBytes({
    cmd: "save_conversation_draft",
    args: { conversationId, text, expectedRevision: Number.MAX_SAFE_INTEGER },
  });
}

function fitsKeepalive(bytes: number): boolean {
  return keepaliveBytesInFlight + bytes <= KEEPALIVE_BODY_LIMIT_BYTES;
}

async function save(
  transport: DraftTransport,
  conversationId: string,
  text: string,
  known: StoredChatDraft,
  handlers: DraftPersistenceHandlers,
): Promise<void> {
  try {
    const result = await saveDraftText(transport, conversationId, text, known);
    useChatStore.getState().updateDraft(conversationId, { persisted: result.saved });
    forgetUnsavedAtClose(conversationId, result.saved.text);
    if (result.replacedOtherEdit) handlers.onReplacedOtherEdit();
  } catch (err) {
    if (parseAppError(err).code === "STO-404") {
      // The conversation was deleted while this save waited; there is nothing left to save to.
      logWarn("chat", "draft_save_conversation_gone", err);
      return;
    }
    logError("chat", "draft_save_failed", err);
    handlers.onSaveFailed(err);
  }
}

/**
 * Queues a save of the conversation's current unsent text behind the one already queued or
 * on the wire, and reads the text and revision only when its turn comes. A save sent next to
 * another one could land first and then be overwritten by the older save's conflict retry.
 * A page-hide save goes out as a keepalive request when it fits under the browser's limit.
 */
function queueSave(conversationId: string, handlers: DraftPersistenceHandlers, pageHide = false): Promise<void> {
  const run = async () => {
    const { persisted, text } = selectChatDraft(useChatStore.getState(), conversationId);
    if (!persisted || text === persisted.text) return;
    const bytes = pageHide ? keepaliveBytes(conversationId, text) : 0;
    if (!pageHide || !fitsKeepalive(bytes)) {
      if (pageHide) logWarn("chat", "draft_save_too_large_for_keepalive", { conversationId, bytes, keepaliveBytesInFlight });
      await save(liveTransport, conversationId, text, persisted, handlers);
      return;
    }
    keepaliveBytesInFlight += bytes;
    try {
      await save(unloadTransport, conversationId, text, persisted, handlers);
    } finally {
      keepaliveBytesInFlight -= bytes;
    }
  };
  pendingSaves.set(conversationId, (pendingSaves.get(conversationId) ?? 0) + 1);
  const next = (saveChains.get(conversationId) ?? Promise.resolve()).then(run).finally(() => {
    const left = (pendingSaves.get(conversationId) ?? 1) - 1;
    if (left) pendingSaves.set(conversationId, left);
    else pendingSaves.delete(conversationId);
  });
  saveChains.set(conversationId, next);
  return next;
}

/**
 * Saves the unsent text without waiting for the typing pause: a reloading or closing page
 * runs neither the timer nor React's cleanup. With nothing queued the save starts in the same
 * event, as a keepalive request that outlives the page. A save that must wait for another one,
 * or is too large for a keepalive request, goes out as a regular request that a closing page
 * may cut off; the tab then remembers the text's fingerprint and the reloaded page tells the
 * user when the stored draft is not that text.
 */
function flushOnHide(conversationId: string, handlers: DraftPersistenceHandlers): void {
  const { persisted, text } = selectChatDraft(useChatStore.getState(), conversationId);
  if (!persisted) return;
  const waiting = pendingSaves.has(conversationId);
  if (!waiting && text === persisted.text) {
    forgetUnsavedAtClose(conversationId);
    return;
  }
  if (!waiting && fitsKeepalive(keepaliveBytes(conversationId, text))) forgetUnsavedAtClose(conversationId);
  else rememberUnsavedAtClose(conversationId, text);
  void queueSave(conversationId, handlers, true);
}

/**
 * Keeps a conversation's unsent composer text in the database: loads it once the
 * conversation tree arrives and saves edits shortly after typing stops, and at once when
 * the page is hidden or unloads, so the draft survives a reload or restart and follows
 * the chat between the desktop and browser windows.
 */
export function useDraftPersistence(conversationId: string | null, handlers: DraftPersistenceHandlers) {
  const storedDraft = useChatStore((state) => conversationId ? state.trees[conversationId]?.draft ?? null : null);
  const persisted = useChatStore((state) => selectChatDraft(state, conversationId).persisted);
  const text = useChatStore((state) => selectChatDraft(state, conversationId).text);
  const handlersRef = useRef(handlers);
  handlersRef.current = handlers;

  useEffect(() => {
    if (!conversationId || !storedDraft || persisted) return;
    if (takeUnsavedAtClose(conversationId, storedDraft.text)) handlersRef.current.onUnsavedAtClose();
    // Text typed before the tree loaded wins; it is saved on top of the stored revision.
    useChatStore.getState().updateDraft(conversationId, (current) => ({
      persisted: storedDraft,
      text: current.text || storedDraft.text,
    }));
  }, [conversationId, storedDraft, persisted]);

  useEffect(() => {
    if (!conversationId || !persisted || text === persisted.text) return;
    const timer = setTimeout(() => void queueSave(conversationId, handlersRef.current), SAVE_DELAY_MS);
    return () => clearTimeout(timer);
  }, [conversationId, persisted, text]);

  useEffect(() => {
    if (!conversationId) return;
    // Leaving the conversation saves whatever is still waiting for the typing pause.
    return () => void queueSave(conversationId, handlersRef.current);
  }, [conversationId]);

  useEffect(() => {
    if (!conversationId) return;
    const flush = () => flushOnHide(conversationId, handlersRef.current);
    const onVisibility = () => {
      if (document.visibilityState === "hidden") flush();
    };
    window.addEventListener("pagehide", flush);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.removeEventListener("pagehide", flush);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [conversationId]);
}

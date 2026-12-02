import { useEffect, useRef } from "react";
import { parseAppError } from "@/core/errors";
import { logError, logWarn } from "@/core/log";
import { ipc } from "@/core/transport";
import type { StoredChatDraft } from "@/core/bindings";
import { saveDraftText, type DraftTransport } from "@/features/chat/draftPersistence";
import { selectChatDraft, useChatStore } from "@/features/chat/store";

const SAVE_DELAY_MS = 500;
/** One save at a time per conversation, so each save starts from the revision the previous one returned. */
const saveChains = new Map<string, Promise<void>>();
/** The save each conversation has on the wire right now: the text it sends and the revision it will store. */
const inFlight = new Map<string, StoredChatDraft>();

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
}

async function save(
  transport: DraftTransport,
  conversationId: string,
  text: string,
  known: StoredChatDraft,
  handlers: DraftPersistenceHandlers,
): Promise<void> {
  inFlight.set(conversationId, { text, revision: known.revision + 1 });
  try {
    const result = await saveDraftText(transport, conversationId, text, known);
    useChatStore.getState().updateDraft(conversationId, (current) => ({
      // A page-hide save may answer after a later one; the stored revision only moves forward.
      persisted: current.persisted && current.persisted.revision > result.saved.revision ? current.persisted : result.saved,
    }));
    if (result.replacedOtherEdit) handlers.onReplacedOtherEdit();
  } catch (err) {
    if (parseAppError(err).code === "STO-404") {
      // The conversation was deleted while this save waited; there is nothing left to save to.
      logWarn("chat", "draft_save_conversation_gone", err);
      return;
    }
    logError("chat", "draft_save_failed", err);
    handlers.onSaveFailed(err);
  } finally {
    if (inFlight.get(conversationId)?.text === text) inFlight.delete(conversationId);
  }
}

function queueSave(conversationId: string, handlers: DraftPersistenceHandlers): Promise<void> {
  const run = async () => {
    const { persisted, text } = selectChatDraft(useChatStore.getState(), conversationId);
    if (!persisted || text === persisted.text) return;
    await save(liveTransport, conversationId, text, persisted, handlers);
  };
  const next = (saveChains.get(conversationId) ?? Promise.resolve()).then(run);
  saveChains.set(conversationId, next);
  return next;
}

/**
 * Sends the unsent text now, without waiting for the typing pause or a save already on
 * the wire: a reloading or closing page runs neither the timer nor React's cleanup, and
 * cannot wait for a response. When a save is on the wire this one builds on the revision
 * that save will store.
 */
function flushOnHide(conversationId: string, handlers: DraftPersistenceHandlers): void {
  const { persisted, text } = selectChatDraft(useChatStore.getState(), conversationId);
  if (!persisted) return;
  const known = inFlight.get(conversationId) ?? persisted;
  if (text === known.text) return;
  const next = save(unloadTransport, conversationId, text, known, handlers);
  saveChains.set(conversationId, next);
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

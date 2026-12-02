import { useEffect, useRef } from "react";
import { parseAppError } from "@/core/errors";
import { logError, logWarn } from "@/core/log";
import { ipc } from "@/core/transport";
import { saveDraftText } from "@/features/chat/draftPersistence";
import { selectChatDraft, useChatStore } from "@/features/chat/store";

const SAVE_DELAY_MS = 500;
/** One save at a time per conversation, so each save starts from the revision the previous one returned. */
const saveChains = new Map<string, Promise<void>>();

interface DraftPersistenceHandlers {
  onReplacedOtherEdit: () => void;
  onSaveFailed: (err: unknown) => void;
}

function queueSave(conversationId: string, handlers: DraftPersistenceHandlers): Promise<void> {
  const run = async () => {
    const { persisted, text } = selectChatDraft(useChatStore.getState(), conversationId);
    if (!persisted || text === persisted.text) return;
    try {
      const result = await saveDraftText(ipc, conversationId, text, persisted);
      useChatStore.getState().updateDraft(conversationId, { persisted: result.saved });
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
  };
  const next = (saveChains.get(conversationId) ?? Promise.resolve()).then(run);
  saveChains.set(conversationId, next);
  return next;
}

/**
 * Keeps a conversation's unsent composer text in the database: loads it once the
 * conversation tree arrives and saves edits shortly after typing stops, so the draft
 * survives a restart and follows the chat between the desktop and browser windows.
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
}

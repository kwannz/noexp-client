import { create } from "zustand";
import type { Conversation } from "@/core/bindings";
import { ipc } from "@/core/transport";
import { mainConversations } from "@/features/chat/store";

/**
 * Sole owner of the sidebar conversation list (GOV-030).
 *
 * `conversations` always holds the main chats (side chats excluded) that match the
 * current search `query`. Every writer goes through `refresh` or `patch`, so a run
 * finishing, a rename or a workspace action can never drop the search filter or let
 * side chats into the sidebar. A response for an older request or query is dropped.
 * The global search dialog (CREAO-01) is the only editor of `query`; closing it clears the query.
 */
interface ConversationListState {
  query: string;
  conversations: Conversation[];
  /** The query `conversations` answers; null until the first list arrives. */
  listedQuery: string | null;
  /** The last refresh failure for the current query, cleared by a newer query or a later success. */
  failure: { query: string; error: unknown } | null;
  setQuery: (query: string) => void;
  /** Refetches for the current query. Returns the list together with the query it answers. */
  refresh: () => Promise<{ query: string; conversations: Conversation[] }>;
  patch: (id: string, fields: Partial<Conversation>) => void;
  /** Every conversation, side chats included, ignoring the search. Does not change the sidebar. */
  listAll: () => Promise<Conversation[]>;
}

let latestRefresh = 0;

export const useConversationList = create<ConversationListState>((set, get) => ({
  query: "",
  conversations: [],
  listedQuery: null,
  failure: null,
  setQuery: (query) => set((state) => ({ query, failure: state.failure?.query === query ? state.failure : null })),
  refresh: async () => {
    const request = ++latestRefresh;
    const query = get().query;
    let conversations: Conversation[];
    try {
      conversations = mainConversations(await ipc.listConversations(query.trim() || null));
    } catch (error) {
      if (request === latestRefresh && get().query === query) set({ failure: { query, error } });
      throw error;
    }
    if (request === latestRefresh && get().query === query) set({ conversations, listedQuery: query, failure: null });
    return { query, conversations };
  },
  patch: (id, fields) =>
    set((state) => ({
      conversations: state.conversations.map((c) => (c.id === id ? { ...c, ...fields } : c)),
    })),
  listAll: () => ipc.listConversations(null),
}));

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
 */
interface ConversationListState {
  query: string;
  conversations: Conversation[];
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
  setQuery: (query) => set({ query }),
  refresh: async () => {
    const request = ++latestRefresh;
    const query = get().query;
    const conversations = mainConversations(await ipc.listConversations(query.trim() || null));
    if (request === latestRefresh && get().query === query) set({ conversations });
    return { query, conversations };
  },
  patch: (id, fields) =>
    set((state) => ({
      conversations: state.conversations.map((c) => (c.id === id ? { ...c, ...fields } : c)),
    })),
  listAll: () => ipc.listConversations(null),
}));

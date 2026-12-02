import { create } from "zustand";
import type { SetStateAction } from "react";
import type {
  Attachment,
  Conversation,
  ConversationTreeView,
  GlobalConfig,
  ReasoningEffort,
  StoredChatDraft,
} from "@/core/bindings";
import { isGatewayConfigured } from "@/core/transport";

export { isGatewayConfigured };

export function mainConversations(conversations: Conversation[]) {
  return conversations.filter((conversation) => !conversation.parentConversationId);
}

/**
 * Returns true when the currently open conversation is already empty and has
 * the same preset and no bound project, so pressing New Chat focuses the composer
 * instead of spawning duplicate empty threads (U-07).
 */
export function shouldReuseEmptyConversation(
  treeView: Pick<ConversationTreeView, "conversation" | "activePath" | "nodes"> | null,
  requestedPresetId: string | null,
): boolean {
  if (!treeView) return false;
  if (treeView.conversation.workspaceRoot || treeView.conversation.worktreePath) return false;
  if (treeView.activePath.length > 0) return false;
  if (Object.keys(treeView.nodes).length > 0) return false;
  return (treeView.conversation.skillId ?? null) === (requestedPresetId ?? null);
}

/**
 * Decides whether clicking a quick starter card can execute immediately or
 * must ask confirmation to protect an in-progress composer draft (D-03).
 */
export function resolveQuickPromptClick(params: {
  currentDraft: string;
}): "run-immediately" | "confirm-with-draft" {
  return params.currentDraft.trim().length > 0
    ? "confirm-with-draft"
    : "run-immediately";
}

export interface EnhancedPromptSnapshot {
  originalPrompt: string;
  enhancedPrompt: string;
  usedGateway: boolean;
}

export interface PendingGatewaySend {
  returnToParent?: boolean;
  conversationId: string | null;
  content: string;
  attachments: Attachment[];
  isOverride: boolean;
}

export interface ConversationDraft {
  text: string;
  attachments: Attachment[];
  enableBrowser: boolean;
  reasoningEffort: ReasoningEffort | null;
  stashedDraft: string | null;
  enhancedSnapshot: EnhancedPromptSnapshot | null;
  enhancing: boolean;
  scrollSignal: number;
  /** Last draft the database acknowledged; null until the conversation tree has loaded. */
  persisted: StoredChatDraft | null;
}

const emptyDraft: ConversationDraft = {
  text: "", attachments: [], enableBrowser: false, reasoningEffort: null,
  stashedDraft: null, enhancedSnapshot: null, enhancing: false, scrollSignal: 0, persisted: null,
};

export function selectChatDraft(state: ChatStoreState, id: string | null) {
  return state.drafts[id ?? ""] ?? emptyDraft;
}

interface ChatStoreState {
  trees: Record<string, ConversationTreeView>;
  retainTrees: (ids: (string | null)[]) => void;
  updateTree: (update: SetStateAction<ConversationTreeView | null>, conversationId: string) => void;
  gatewayConfigured: boolean;
  drafts: Record<string, ConversationDraft>;
  updateDraft: (id: string | null, patch: Partial<ConversationDraft> | ((current: ConversationDraft) => Partial<ConversationDraft>)) => void;
  pendingGatewaySends: Record<string, PendingGatewaySend>;
  setGatewayConfigured: (configured: boolean) => void;
  setPendingGatewaySend: (pending: PendingGatewaySend) => void;
  takeConfiguredGatewaySends: (saved: Pick<GlobalConfig, "gatewayBaseUrl" | "apiKey" | "hasApiKey">) => PendingGatewaySend[];
  clearPendingGatewaySends: () => void;
}

export const useChatStore = create<ChatStoreState>((set, get) => ({
  trees: {},
  retainTrees: (ids) => set((state) => {
    const expired = Object.keys(state.trees).filter((id) => !ids.includes(id));
    if (!expired.length) return state;
    const trees = { ...state.trees };
    for (const id of expired) delete trees[id];
    return { trees };
  }),
  updateTree: (update, id) => set((state) => {
    const previous = state.trees[id] ?? null;
    const tree = typeof update === "function" ? update(previous) : update;
    if (previous === tree) return state;
    const trees = { ...state.trees };
    if (tree) trees[id] = tree;
    else delete trees[id];
    return { trees };
  }),
  gatewayConfigured: false,
  drafts: {},
  updateDraft: (id, patch) => set((state) => {
    const current = selectChatDraft(state, id);
    const updates = typeof patch === "function" ? patch(current) : patch;
    return { drafts: { ...state.drafts, [id ?? ""]: { ...current, ...updates } } };
  }),
  pendingGatewaySends: {},
  setGatewayConfigured: (configured) => set({ gatewayConfigured: configured }),
  setPendingGatewaySend: (pending) => set((state) => ({
    pendingGatewaySends: { ...state.pendingGatewaySends, [pending.conversationId ?? ""]: pending },
  })),
  takeConfiguredGatewaySends: (saved) => {
    if (!isGatewayConfigured(saved)) return [];
    const pending = Object.values(get().pendingGatewaySends);
    if (pending.length) set({ pendingGatewaySends: {} });
    return pending;
  },
  clearPendingGatewaySends: () => set({ pendingGatewaySends: {} }),
}));

/** What one send took from a conversation's draft: the draft text at send time and its payload. */
export interface SentDraft {
  text: string;
  content: string;
  attachments: Attachment[];
}

/**
 * Waits for the backend's send receipt, then removes exactly what was sent from the draft.
 * A rejected send throws before the draft is touched, so its text and attachments stay (D-02);
 * text typed while the send was in flight is kept. `sent` is null for sends that never came
 * from the draft (quick-starter overrides, D-03).
 */
export async function settleDraftSend<T>(id: string | null, sent: SentDraft | null, receipt: Promise<T>): Promise<T> {
  const accepted = await receipt;
  if (sent) useChatStore.getState().updateDraft(id, (current) => ({
    text: current.text.trim() === sent.content && current.text === sent.text ? "" : current.text,
    attachments: current.attachments.filter((item) => !sent.attachments.some((done) => done.id === item.id)),
    enhancedSnapshot: null,
  }));
  return accepted;
}

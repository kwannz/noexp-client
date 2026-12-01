/**
 * Single Source of Truth (M12 #6):
 * Sole owner of transient composer draft helpers (`currentDraft`, `stashedDraft`,
 * `enhancedSnapshot`, `pendingGatewaySend`, and mirrored `gatewayConfigured`).
 */
import { create } from "zustand";
import type {
  Attachment,
  ConversationTreeView,
  GlobalConfig,
} from "@/core/bindings";
import { isGatewayConfigured } from "@/core/transport";

export { isGatewayConfigured };

/**
 * Returns true when the currently open conversation is already empty and has
 * the same preset as requested, so pressing New Chat focuses the composer
 * instead of spawning duplicate empty threads (U-07).
 */
export function shouldReuseEmptyConversation(
  treeView: Pick<ConversationTreeView, "conversation" | "activePath" | "nodes"> | null,
  requestedPresetId: string | null,
): boolean {
  if (!treeView) return false;
  if (treeView.activePath.length > 0) return false;
  if (Object.keys(treeView.nodes).length > 0) return false;
  return (treeView.conversation.presetId ?? null) === (requestedPresetId ?? null);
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
  content: string;
  attachments: Attachment[];
  isOverride: boolean;
}

/**
 * Resolves whether saving gateway settings should automatically dispatch a
 * preserved pending send (M4 / Card 1 Item 8b).
 */
export function resolvePostGatewaySaveSend(
  savedConfig: Pick<GlobalConfig, "gatewayBaseUrl" | "apiKey" | "hasApiKey"> | null,
  pending: PendingGatewaySend | null,
): PendingGatewaySend | null {
  if (!pending || !isGatewayConfigured(savedConfig)) {
    return null;
  }
  return pending;
}

interface ChatStoreState {
  gatewayConfigured: boolean;
  currentDraft: string;
  stashedDraft: string | null;
  enhancedSnapshot: EnhancedPromptSnapshot | null;
  pendingGatewaySend: PendingGatewaySend | null;
  setGatewayConfigured: (configured: boolean) => void;
  setCurrentDraft: (draft: string) => void;
  stashDraft: (draft: string) => void;
  clearStashedDraft: () => void;
  setEnhancedSnapshot: (snapshot: EnhancedPromptSnapshot | null) => void;
  setPendingGatewaySend: (pending: PendingGatewaySend | null) => void;
  consumePendingGatewaySend: () => PendingGatewaySend | null;
  clearPendingGatewaySend: () => void;
}

export const useChatStore = create<ChatStoreState>((set, get) => ({
  gatewayConfigured: false,
  currentDraft: "",
  stashedDraft: null,
  enhancedSnapshot: null,
  pendingGatewaySend: null,

  setGatewayConfigured: (configured) => set({ gatewayConfigured: configured }),
  setCurrentDraft: (draft) => set({ currentDraft: draft }),
  stashDraft: (draft) =>
    set({ stashedDraft: draft.trim().length > 0 ? draft : null }),
  clearStashedDraft: () => set({ stashedDraft: null }),
  setEnhancedSnapshot: (snapshot) => set({ enhancedSnapshot: snapshot }),
  setPendingGatewaySend: (pending) => set({ pendingGatewaySend: pending }),
  consumePendingGatewaySend: () => {
    const current = get().pendingGatewaySend;
    if (current !== null) {
      set({ pendingGatewaySend: null });
    }
    return current;
  },
  clearPendingGatewaySend: () => set({ pendingGatewaySend: null }),
}));

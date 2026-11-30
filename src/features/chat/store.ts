import { create } from "zustand";
import type { ConversationTreeView, GlobalConfig } from "@/core/bindings";
import { isLocalGatewayUrl } from "@/core/transport";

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
 * Checks whether the gateway has enough configuration to send live requests (U-01).
 * Loopback gateways (Ollama, LM Studio, etc.) do not require an API key;
 * remote gateways require either a saved keychain key (`hasApiKey`) or inline `apiKey`.
 */
export function isGatewayConfigured(
  config: Pick<GlobalConfig, "gatewayBaseUrl" | "apiKey" | "hasApiKey"> | null,
): boolean {
  if (!config) return false;
  const baseUrl = config.gatewayBaseUrl.trim();
  if (!baseUrl) return false;
  if (isLocalGatewayUrl(baseUrl)) return true;
  return Boolean(config.hasApiKey || config.apiKey.trim());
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

interface ChatStoreState {
  gatewayConfigured: boolean;
  currentDraft: string;
  stashedDraft: string | null;
  enhancedSnapshot: EnhancedPromptSnapshot | null;
  setGatewayConfigured: (configured: boolean) => void;
  setCurrentDraft: (draft: string) => void;
  stashDraft: (draft: string) => void;
  clearStashedDraft: () => void;
  setEnhancedSnapshot: (snapshot: EnhancedPromptSnapshot | null) => void;
}

export const useChatStore = create<ChatStoreState>((set) => ({
  gatewayConfigured: false,
  currentDraft: "",
  stashedDraft: null,
  enhancedSnapshot: null,

  setGatewayConfigured: (configured) => set({ gatewayConfigured: configured }),
  setCurrentDraft: (draft) => set({ currentDraft: draft }),
  stashDraft: (draft) =>
    set({ stashedDraft: draft.trim().length > 0 ? draft : null }),
  clearStashedDraft: () => set({ stashedDraft: null }),
  setEnhancedSnapshot: (snapshot) => set({ enhancedSnapshot: snapshot }),
}));

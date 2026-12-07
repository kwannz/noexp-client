/**
 * 职责：会话树缓存、草稿与待发网关队列（`useChatStore`）、回合级内联错误态，以及 60Hz 隔离流式缓冲切片（`useStreamingBufferStore`）。
 * 边界与依赖：归属 `src/features/chat/`，仅依赖 `zustand`、`@/core/bindings` 与 `@/core/transport`，零跨 `features/*` 引用。
 * 核心不变量/约束：流式增量仅更新 `useStreamingBufferStore.byMessageId` 并仅由 `<StreamingMessage>` 订阅；回合终态前 `trees` 引用保持恒定。
 */
import { create } from "zustand";
import type { SetStateAction } from "react";
import type {
  Attachment,
  Conversation,
  ConversationTreeView,
  GlobalConfig,
  PersistedToolCall,
  ReasoningEffort,
  RunToolExecutionPayload,
  StoredChatDraft,
} from "@/core/bindings";
import { isGatewayConfigured } from "@/core/transport";

export { isGatewayConfigured };

export interface StreamingBufferEntry {
  content: string;
  reasoning: string;
  seq: number;
}

export interface LiveToolExecutionItem {
  toolCallId: string;
  toolName: string;
  status: "running" | "done" | "error";
  argumentsJson: string | null;
  output: string | null;
  exitCode: number | null;
  diff: string | null;
}

export interface StreamingBufferSlice {
  byMessageId: Record<string, StreamingBufferEntry>;
  toolCallsByMessage: Record<string, LiveToolExecutionItem[]>;
  upsertBatch: (entries: ReadonlyArray<{ messageId: string; entry: StreamingBufferEntry }>) => void;
  upsertToolExecution: (payload: RunToolExecutionPayload) => void;
  clearToolCalls: (messageId: string) => void;
  removeMessage: (messageId: string) => void;
  resetAll: () => void;
}

export const useStreamingBufferStore = create<StreamingBufferSlice>((set) => ({
  byMessageId: {},
  toolCallsByMessage: {},
  upsertBatch: (entries) => {
    if (entries.length === 0) return;
    set((state) => {
      let next: Record<string, StreamingBufferEntry> | null = null;
      for (const { messageId, entry } of entries) {
        const prev = (next ?? state.byMessageId)[messageId];
        if (prev && prev.content === entry.content && prev.reasoning === entry.reasoning && prev.seq === entry.seq) {
          continue;
        }
        if (!next) next = { ...state.byMessageId };
        next[messageId] = entry;
      }
      return next ? { byMessageId: next } : state;
    });
  },
  upsertToolExecution: (payload) =>
    set((state) => {
      const list = state.toolCallsByMessage[payload.messageId] ?? [];
      const idx = list.findIndex((item) => item.toolCallId === payload.toolCallId);
      const nextList = list.slice();
      if (idx === -1) {
        nextList.push({
          toolCallId: payload.toolCallId,
          toolName: payload.toolName || "tool",
          status: payload.phase === "end" ? (payload.isError ? "error" : "done") : "running",
          argumentsJson: payload.argumentsJson ?? null,
          output: payload.output ?? null,
          exitCode: payload.exitCode ?? null,
          diff: payload.diff ?? null,
        });
      } else {
        const prev = nextList[idx];
        nextList[idx] = {
          toolCallId: prev.toolCallId,
          toolName: payload.toolName || prev.toolName,
          status: payload.phase === "end" ? (payload.isError ? "error" : "done") : prev.status,
          argumentsJson: payload.argumentsJson ?? prev.argumentsJson,
          output: payload.output ?? prev.output,
          exitCode: payload.exitCode ?? prev.exitCode,
          diff: payload.diff ?? prev.diff,
        };
      }
      return {
        toolCallsByMessage: {
          ...state.toolCallsByMessage,
          [payload.messageId]: nextList,
        },
      };
    }),
  clearToolCalls: (messageId) =>
    set((state) => {
      if (!(messageId in state.toolCallsByMessage)) return state;
      const nextTools = { ...state.toolCallsByMessage };
      delete nextTools[messageId];
      return { toolCallsByMessage: nextTools };
    }),
  removeMessage: (messageId) =>
    set((state) => {
      const hasBuf = messageId in state.byMessageId;
      const hasTools = messageId in state.toolCallsByMessage;
      if (!hasBuf && !hasTools) return state;
      const nextBuf = hasBuf ? { ...state.byMessageId } : state.byMessageId;
      const nextTools = hasTools ? { ...state.toolCallsByMessage } : state.toolCallsByMessage;
      if (hasBuf) delete nextBuf[messageId];
      if (hasTools) delete nextTools[messageId];
      return { byMessageId: nextBuf, toolCallsByMessage: nextTools };
    }),
  resetAll: () =>
    set((state) =>
      Object.keys(state.byMessageId).length === 0 && Object.keys(state.toolCallsByMessage).length === 0
        ? state
        : { byMessageId: {}, toolCallsByMessage: {} },
    ),
}));

export function mainConversations(conversations: Conversation[]) {
  return conversations.filter((conversation) => !conversation.parentConversationId);
}

export function shouldReuseEmptyConversation(
  treeView: Pick<ConversationTreeView, "conversation" | "activePath" | "nodes"> | null,
  requestedPresetId: string | null,
): boolean {
  if (!treeView) return false;
  if (treeView.conversation.groupBotCount > 0) return false;
  if (treeView.conversation.workspaceRoot || treeView.conversation.worktreePath) return false;
  if (treeView.activePath.length > 0) return false;
  if (Object.keys(treeView.nodes).length > 0) return false;
  return (treeView.conversation.skillId ?? null) === (requestedPresetId ?? null);
}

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
  turnErrors: Record<string, unknown>;
  setTurnError: (conversationId: string | null, error: unknown) => void;
  gatewayConfigured: boolean;
  drafts: Record<string, ConversationDraft>;
  updateDraft: (id: string | null, patch: Partial<ConversationDraft> | ((current: ConversationDraft) => Partial<ConversationDraft>)) => void;
  pendingGatewaySends: Record<string, PendingGatewaySend>;
  setGatewayConfigured: (configured: boolean) => void;
  setPendingGatewaySend: (pending: PendingGatewaySend) => void;
  takeConfiguredGatewaySends: (saved: Pick<GlobalConfig, "apiKey" | "hasApiKey">) => PendingGatewaySend[];
  clearPendingGatewaySends: () => void;
  toolOutputsExpanded: boolean;
  toolOutputsEpoch: number;
  toggleToolOutputsExpanded: () => void;
  thinkingBlocksExpanded: boolean;
  thinkingBlocksEpoch: number;
  toggleThinkingBlocksExpanded: () => void;
  persistedToolCalls: Record<string, Record<string, PersistedToolCall[]>>;
  setPersistedToolCalls: (conversationId: string, items: PersistedToolCall[]) => void;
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
  turnErrors: {},
  setTurnError: (conversationId, error) => set((state) => {
    const key = conversationId ?? "";
    if (error == null) {
      if (!(key in state.turnErrors)) return state;
      const next = { ...state.turnErrors };
      delete next[key];
      return { turnErrors: next };
    }
    if (state.turnErrors[key] === error) return state;
    return { turnErrors: { ...state.turnErrors, [key]: error } };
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
  toolOutputsExpanded: false,
  toolOutputsEpoch: 0,
  toggleToolOutputsExpanded: () => set((state) => ({
    toolOutputsExpanded: !state.toolOutputsExpanded,
    toolOutputsEpoch: state.toolOutputsEpoch + 1,
  })),
  thinkingBlocksExpanded: false,
  thinkingBlocksEpoch: 0,
  toggleThinkingBlocksExpanded: () => set((state) => ({
    thinkingBlocksExpanded: !state.thinkingBlocksExpanded,
    thinkingBlocksEpoch: state.thinkingBlocksEpoch + 1,
  })),
  persistedToolCalls: {},
  setPersistedToolCalls: (conversationId, items) => set((state) => {
    const prevConv = state.persistedToolCalls[conversationId];
    const grouped: Record<string, PersistedToolCall[]> = {};
    for (const item of items) {
      const bucket = grouped[item.messageId] ?? [];
      bucket.push(item);
      grouped[item.messageId] = bucket;
    }
    let changed = !prevConv || Object.keys(prevConv).length !== Object.keys(grouped).length;
    for (const [msgId, nextBucket] of Object.entries(grouped)) {
      const prevBucket = prevConv?.[msgId];
      if (
        prevBucket &&
        prevBucket.length === nextBucket.length &&
        prevBucket.every((a, i) => {
          const b = nextBucket[i];
          return (
            a.callId === b.callId &&
            a.turn === b.turn &&
            a.toolName === b.toolName &&
            a.isError === b.isError &&
            a.arguments === b.arguments &&
            a.output === b.output
          );
        })
      ) {
        grouped[msgId] = prevBucket;
      } else {
        changed = true;
      }
    }
    if (!changed) return state;
    return {
      persistedToolCalls: {
        ...state.persistedToolCalls,
        [conversationId]: grouped,
      },
    };
  }),
}));

export interface SentDraft {
  text: string;
  content: string;
  attachments: Attachment[];
}

export async function settleDraftSend<T>(id: string | null, sent: SentDraft | null, receipt: Promise<T>): Promise<T> {
  const accepted = await receipt;
  if (sent) useChatStore.getState().updateDraft(id, (current) => ({
    text: current.text.trim() === sent.content && current.text === sent.text ? "" : current.text,
    attachments: current.attachments.filter((item) => !sent.attachments.some((done) => done.id === item.id)),
    enhancedSnapshot: null,
  }));
  return accepted;
}

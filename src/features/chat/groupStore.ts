/**
 * 职责：群聊会话状态仓库（成员列表、发言模式、主持人、活跃回合与缓存清理）及 `@Name` / 发言模式解析。
 * 边界与依赖：归属 `src/features/chat/`，依赖 `zustand`、`@/core/bindings` 与 `./groupBotMeta`。
 * 核心不变量/约束：已暂停成员永不被自动选为默认主持人或活跃发言者；删除群聊后经 `clearGroup` 彻底清除残留缓存。
 */
import { create } from "zustand";
import type { GroupBot, GroupMode, GroupRoundPayload } from "@/core/bindings";
import { parseBotProfileMeta } from "@/features/chat/groupBotMeta";

/** How the next group message is answered when it names no member. */
export type GroupModeChoice = "round_robin" | "parallel" | "moderator";

export interface GroupConversationState {
  bots: GroupBot[];
  loaded: boolean;
  mode: GroupModeChoice;
  moderatorId: string | null;
  activeRoundId: string | null;
  lastRound: GroupRoundPayload | null;
  /** The member editor is open. */
  editing: boolean;
}

const EMPTY: GroupConversationState = {
  // GC-02: without a named member, the moderator picks who answers.
  bots: [], loaded: false, mode: "moderator", moderatorId: null, activeRoundId: null, lastRound: null, editing: false,
};

interface GroupStore {
  groups: Record<string, GroupConversationState>;
  patch: (conversationId: string, patch: Partial<GroupConversationState>) => void;
  finishRound: (round: GroupRoundPayload) => void;
  clearGroup: (conversationId: string) => void;
}

export const useGroupStore = create<GroupStore>((set) => ({
  groups: {},
  patch: (conversationId, patch) => set((state) => ({
    groups: { ...state.groups, [conversationId]: { ...(state.groups[conversationId] ?? EMPTY), ...patch } },
  })),
  finishRound: (round) => set((state) => {
    const current = state.groups[round.conversationId] ?? EMPTY;
    return { groups: { ...state.groups, [round.conversationId]: { ...current, activeRoundId: null, lastRound: round } } };
  }),
  clearGroup: (conversationId) => set((state) => {
    if (!(conversationId in state.groups)) return state;
    const next = { ...state.groups };
    delete next[conversationId];
    return { groups: next };
  }),
}));

export function groupState(conversationId: string | null | undefined): GroupConversationState {
  if (!conversationId) return EMPTY;
  return useGroupStore.getState().groups[conversationId] ?? EMPTY;
}

/**
 * The members named with `@Name` in the message, in the order written. Names match
 * case-insensitively and must be followed by whitespace, punctuation or the end.
 */
export function mentionedBots(text: string, bots: GroupBot[]): string[] {
  const found: Array<{ at: number; id: string }> = [];
  const lower = text.toLowerCase();
  for (const bot of bots) {
    const token = `@${bot.name.toLowerCase()}`;
    let at = lower.indexOf(token);
    while (at >= 0) {
      const before = at === 0 ? " " : lower[at - 1];
      const after = lower[at + token.length] ?? " ";
      if (/\s/.test(before) && !/[\p{L}\p{N}_-]/u.test(after)) {
        found.push({ at, id: bot.id });
        break;
      }
      at = lower.indexOf(token, at + 1);
    }
  }
  return found.sort((a, b) => a.at - b.at).map((entry) => entry.id);
}

/** The mode sent with a message: named members win over the chosen default; paused bots are never selected. */
export function resolveGroupMode(text: string, state: GroupConversationState): GroupMode {
  const activeBots = state.bots.filter((bot) => !parseBotProfileMeta(bot.role).paused);
  const named = mentionedBots(text, activeBots);
  if (named.length > 0) return { mode: "mention", bots: named };
  if (state.mode === "moderator") {
    const moderator = state.moderatorId && activeBots.some((bot) => bot.id === state.moderatorId)
      ? state.moderatorId : activeBots[0]?.id;
    return { mode: "moderator", moderator: moderator ?? "" };
  }
  return { mode: state.mode };
}

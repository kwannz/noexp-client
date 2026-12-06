/**
 * 职责：Orca 风格群聊 Bot 画像编解码器（专长、头像色、暂停态、自定义系统提示、MCP 开关、私聊锚点与可复用目录）与彩色头像派生纯函数。
 * 边界与依赖：归属 `src/features/chat/`，仅依赖 `@/core/bindings`、`@/core/log` 与 `@/core/randomId`，零跨 `features/` 依赖与零 `as` 断言。
 * 核心不变量/约束：`parseBotProfileMeta(encodeBotProfileMeta(m))` 对任意 Unicode 字符串构成严格双射；纯字符串 `role` 保持原样向后兼容。
 */
import type { GroupBot, ModelSpec } from "@/core/bindings";
import { logWarn } from "@/core/log";
import { randomUuid } from "@/core/randomId";

const BOT_META_PREFIX = '{"$bot":1,';
const SAVED_BOTS_STORAGE_KEY = "noexp.orca.savedBots.v1";

export interface BotProfileMeta {
  role: string | null;
  specialty: string | null;
  avatarColor: string | null;
  paused: boolean;
  systemPrompt?: string;
  allowMcp?: boolean;
  homeConversationId?: string;
  botKey?: string;
}

export interface SavedBotProfile {
  botKey: string;
  name: string;
  role: string | null;
  specialty: string | null;
  avatarColor: string | null;
  modelId: string;
  systemPrompt?: string;
  allowMcp?: boolean;
  homeConversationId?: string;
  updatedAt: string;
}

export type BotAvatarColorId = "terracotta" | "cobalt" | "emerald" | "violet" | "amber" | "slate";

export interface BotAvatarPalette {
  id: BotAvatarColorId;
  bg: string;
  text: string;
  swatch: string;
}

export const BOT_AVATAR_COLORS: readonly BotAvatarPalette[] = [
  { id: "terracotta", bg: "bg-[#C15F3C]", text: "text-white", swatch: "#C15F3C" },
  { id: "cobalt", bg: "bg-[#355EA8]", text: "text-white", swatch: "#355EA8" },
  { id: "emerald", bg: "bg-[#1E7E53]", text: "text-white", swatch: "#1E7E53" },
  { id: "violet", bg: "bg-[#6D4CA5]", text: "text-white", swatch: "#6D4CA5" },
  { id: "amber", bg: "bg-[#B8761A]", text: "text-white", swatch: "#B8761A" },
  { id: "slate", bg: "bg-[#4A5568]", text: "text-white", swatch: "#4A5568" },
];

const isRecord = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);

const optString = (v: unknown): string | null => (typeof v === "string" ? v : null);

export function parseBotProfileMeta(raw: string | null | undefined): BotProfileMeta {
  if (raw == null) {
    return { role: null, specialty: null, avatarColor: null, paused: false };
  }
  if (raw.startsWith(BOT_META_PREFIX)) {
    try {
      const parsed: unknown = JSON.parse(raw);
      if (isRecord(parsed) && parsed.$bot === 1) {
        const result: BotProfileMeta = {
          role: optString(parsed.role),
          specialty: optString(parsed.specialty),
          avatarColor: optString(parsed.avatarColor),
          paused: parsed.paused === true,
        };
        if (typeof parsed.systemPrompt === "string") result.systemPrompt = parsed.systemPrompt;
        if (typeof parsed.allowMcp === "boolean") result.allowMcp = parsed.allowMcp;
        if (typeof parsed.homeConversationId === "string") result.homeConversationId = parsed.homeConversationId;
        if (typeof parsed.botKey === "string") result.botKey = parsed.botKey;
        return result;
      }
    } catch (err) {
      logWarn("group", "parse_bot_profile_meta_failed", err);
    }
  }
  return { role: raw, specialty: null, avatarColor: null, paused: false };
}

export function encodeBotProfileMeta(meta: BotProfileMeta): string | null {
  const needsEnvelope =
    meta.specialty !== null
    || meta.avatarColor !== null
    || meta.paused
    || meta.systemPrompt !== undefined
    || meta.allowMcp !== undefined
    || meta.homeConversationId !== undefined
    || meta.botKey !== undefined
    || Boolean(meta.role && meta.role.startsWith(BOT_META_PREFIX));
  if (!needsEnvelope) return meta.role;
  const envelope: Record<string, unknown> = {
    $bot: 1,
    role: meta.role,
    specialty: meta.specialty,
    avatarColor: meta.avatarColor,
    paused: meta.paused,
  };
  if (meta.systemPrompt !== undefined) envelope.systemPrompt = meta.systemPrompt;
  if (meta.allowMcp !== undefined) envelope.allowMcp = meta.allowMcp;
  if (meta.homeConversationId !== undefined) envelope.homeConversationId = meta.homeConversationId;
  if (meta.botKey !== undefined) envelope.botKey = meta.botKey;
  return JSON.stringify(envelope);
}

export function resolveBotAvatarColor(bot: Pick<GroupBot, "id" | "name" | "role">): BotAvatarPalette {
  const meta = parseBotProfileMeta(bot.role);
  if (meta.avatarColor) {
    const found = BOT_AVATAR_COLORS.find((c) => c.id === meta.avatarColor);
    if (found) return found;
  }
  const seed = `${bot.id}:${bot.name}`;
  let hash = 0;
  for (let i = 0; i < seed.length; i += 1) {
    hash = (hash * 31 + seed.charCodeAt(i)) >>> 0;
  }
  return BOT_AVATAR_COLORS[hash % BOT_AVATAR_COLORS.length];
}

export function botInitials(name: string): string {
  const trimmed = name.trim();
  if (!trimmed) return "B";
  const words = trimmed.split(/\s+/);
  if (words.length >= 2) {
    return `${words[0][0] ?? ""}${words[1][0] ?? ""}`.toUpperCase();
  }
  return trimmed.slice(0, 2).toUpperCase();
}

export function createOrcaBot(
  models: ModelSpec[],
  index: number,
  overrides?: Partial<BotProfileMeta> & { name?: string; modelId?: string },
  fallbackModelId?: string | null,
): GroupBot {
  const chatOnly = models.filter((m) => m.kind !== "image");
  const palette = BOT_AVATAR_COLORS[index % BOT_AVATAR_COLORS.length];
  const meta: BotProfileMeta = {
    role: overrides?.role ?? null,
    specialty: overrides?.specialty ?? null,
    avatarColor: overrides?.avatarColor ?? palette.id,
    paused: overrides?.paused ?? false,
    ...(overrides?.systemPrompt !== undefined ? { systemPrompt: overrides.systemPrompt } : {}),
    ...(overrides?.allowMcp !== undefined ? { allowMcp: overrides.allowMcp } : {}),
    ...(overrides?.homeConversationId !== undefined ? { homeConversationId: overrides.homeConversationId } : {}),
    ...(overrides?.botKey !== undefined ? { botKey: overrides.botKey } : {}),
  };
  return {
    id: randomUuid(),
    name: overrides?.name ?? `Bot ${index + 1}`,
    modelId: overrides?.modelId ?? chatOnly[index % Math.max(1, chatOnly.length)]?.id ?? chatOnly[0]?.id ?? fallbackModelId ?? "",
    role: encodeBotProfileMeta(meta),
    reasoningEffort: "default",
    palaceId: null,
  };
}

export function createDefaultGroupBots(models: ModelSpec[], fallbackModelId?: string | null): GroupBot[] {
  return [
    createOrcaBot(models, 0, { name: "Leo" }, fallbackModelId),
    createOrcaBot(models, 1, { name: "Nova" }, fallbackModelId),
  ];
}

function getStorage(): Storage | null {
  try {
    if (typeof globalThis !== "undefined" && "localStorage" in globalThis && globalThis.localStorage) {
      return globalThis.localStorage;
    }
  } catch (err) {
    logWarn("group", "access_saved_bots_storage_failed", err);
  }
  return null;
}

function parseSavedBotProfile(raw: unknown): SavedBotProfile | null {
  if (!isRecord(raw)) return null;
  if (typeof raw.botKey !== "string" || !raw.botKey.trim()) return null;
  if (typeof raw.name !== "string" || !raw.name.trim()) return null;
  if (typeof raw.modelId !== "string") return null;
  if (typeof raw.updatedAt !== "string") return null;
  const profile: SavedBotProfile = {
    botKey: raw.botKey,
    name: raw.name,
    role: optString(raw.role),
    specialty: optString(raw.specialty),
    avatarColor: optString(raw.avatarColor),
    modelId: raw.modelId,
    updatedAt: raw.updatedAt,
  };
  if (typeof raw.systemPrompt === "string") profile.systemPrompt = raw.systemPrompt;
  if (typeof raw.allowMcp === "boolean") profile.allowMcp = raw.allowMcp;
  if (typeof raw.homeConversationId === "string") profile.homeConversationId = raw.homeConversationId;
  return profile;
}

function writeSavedBotProfiles(profiles: SavedBotProfile[]): void {
  const storage = getStorage();
  if (!storage) return;
  try {
    storage.setItem(SAVED_BOTS_STORAGE_KEY, JSON.stringify(profiles));
  } catch (err) {
    logWarn("group", "write_saved_bots_storage_failed", err);
  }
}

export function loadSavedBotProfiles(): SavedBotProfile[] {
  const storage = getStorage();
  if (!storage) return [];
  try {
    const raw = storage.getItem(SAVED_BOTS_STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed
      .map(parseSavedBotProfile)
      .filter((item): item is SavedBotProfile => item !== null)
      .sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
  } catch (err) {
    logWarn("group", "load_saved_bots_storage_failed", err);
    return [];
  }
}

export function upsertSavedBotProfile(
  input: Omit<SavedBotProfile, "updatedAt"> & { updatedAt?: string },
): SavedBotProfile[] {
  const key = input.botKey.trim() || randomUuid();
  const nextItem: SavedBotProfile = {
    botKey: key,
    name: input.name.trim() || "Bot",
    role: input.role,
    specialty: input.specialty,
    avatarColor: input.avatarColor,
    modelId: input.modelId,
    updatedAt: input.updatedAt ?? new Date().toISOString(),
    ...(input.systemPrompt !== undefined ? { systemPrompt: input.systemPrompt } : {}),
    ...(input.allowMcp !== undefined ? { allowMcp: input.allowMcp } : {}),
    ...(input.homeConversationId !== undefined ? { homeConversationId: input.homeConversationId } : {}),
  };
  const existing = loadSavedBotProfiles().filter((item) => item.botKey !== key);
  const next = [nextItem, ...existing].sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
  writeSavedBotProfiles(next);
  return next;
}

export function deleteSavedBotProfile(botKey: string): SavedBotProfile[] {
  const next = loadSavedBotProfiles().filter((item) => item.botKey !== botKey);
  writeSavedBotProfiles(next);
  return next;
}

export function savedBotProfileFromGroupBot(bot: GroupBot): Omit<SavedBotProfile, "updatedAt"> {
  const meta = parseBotProfileMeta(bot.role);
  return {
    botKey: meta.botKey?.trim() || bot.id,
    name: bot.name,
    role: meta.role,
    specialty: meta.specialty,
    avatarColor: meta.avatarColor,
    modelId: bot.modelId,
    ...(meta.systemPrompt !== undefined ? { systemPrompt: meta.systemPrompt } : {}),
    ...(meta.allowMcp !== undefined ? { allowMcp: meta.allowMcp } : {}),
    ...(meta.homeConversationId !== undefined ? { homeConversationId: meta.homeConversationId } : {}),
  };
}

/**
 * 职责：Orca 风格群聊 Bot 画像编解码器（专长、头像色、暂停态）与彩色头像派生纯函数，与 Rust `kernel::group::BotProfileMeta` 保持双向无损一致。
 * 边界与依赖：归属 `src/features/chat/`，仅依赖 `@/core/bindings` 与 `@/core/randomId`，零副作用与零 `as` 断言。
 * 核心不变量/约束：`parseBotProfileMeta(encodeBotProfileMeta(m))` 对任意字符串构成严格双射；纯字符串 `role` 保持原样向后兼容。
 */
import type { GroupBot, ModelSpec } from "@/core/bindings";
import { logWarn } from "@/core/log";
import { randomUuid } from "@/core/randomId";

const BOT_META_PREFIX = '{"$bot":1,';

export interface BotProfileMeta {
  role: string | null;
  specialty: string | null;
  avatarColor: string | null;
  paused: boolean;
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
        return {
          role: optString(parsed.role),
          specialty: optString(parsed.specialty),
          avatarColor: optString(parsed.avatarColor),
          paused: parsed.paused === true,
        };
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
    || Boolean(meta.role && meta.role.startsWith(BOT_META_PREFIX));
  if (!needsEnvelope) return meta.role;
  return JSON.stringify({
    $bot: 1,
    role: meta.role,
    specialty: meta.specialty,
    avatarColor: meta.avatarColor,
    paused: meta.paused,
  });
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
  overrides?: Partial<BotProfileMeta> & { name?: string },
  fallbackModelId?: string | null,
): GroupBot {
  const chatOnly = models.filter((m) => m.kind !== "image");
  const palette = BOT_AVATAR_COLORS[index % BOT_AVATAR_COLORS.length];
  const meta: BotProfileMeta = {
    role: overrides?.role ?? null,
    specialty: overrides?.specialty ?? null,
    avatarColor: overrides?.avatarColor ?? palette.id,
    paused: overrides?.paused ?? false,
  };
  return {
    id: randomUuid(),
    name: overrides?.name ?? `Bot ${index + 1}`,
    modelId: chatOnly[index % Math.max(1, chatOnly.length)]?.id ?? chatOnly[0]?.id ?? fallbackModelId ?? "",
    role: encodeBotProfileMeta(meta),
    reasoningEffort: "default",
    palaceId: null,
  };
}

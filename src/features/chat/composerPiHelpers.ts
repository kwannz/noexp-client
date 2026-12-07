/**
 * 职责：承载 `pi` 对齐的输入框纯函数解析（`!cmd`/`!!cmd` 识别、`/skill:<query>` 过滤与 `pi` 斜杠命令集）。
 * 边界与依赖：归属 `src/features/chat/`，仅依赖 `@/core/bindings`、`@/core/models` 与 `@/core/i18n`，不持有状态或副作用。
 * 核心不变量/约束：纯函数可独立单测与属性测试；`pi` 斜杠命令仅在调用方注入 `onPiSlashCommand` 时注入菜单，不影响隔离测试快照。
 */
import type { ModelSpec, PiDiscoveredSkill, ReasoningEffort, Skill } from "@/core/bindings";
import type { TranslationKey } from "@/core/i18n";
import { availableReasoningEfforts } from "@/core/models";

export type PiSlashCommandId = "new" | "model" | "thinking" | "export" | "session" | "copy" | "hotkeys";

export interface PiSlashCommandDef {
  name: `/${PiSlashCommandId}`;
  id: PiSlashCommandId;
  description: TranslationKey;
}

export const PI_SLASH_COMMANDS: readonly PiSlashCommandDef[] = [
  { name: "/new", id: "new", description: "composer.piCmdNew" },
  { name: "/model", id: "model", description: "composer.piCmdModel" },
  { name: "/thinking", id: "thinking", description: "composer.piCmdThinking" },
  { name: "/export", id: "export", description: "composer.piCmdExport" },
  { name: "/session", id: "session", description: "composer.piCmdSession" },
  { name: "/copy", id: "copy", description: "composer.piCmdCopy" },
  { name: "/hotkeys", id: "hotkeys", description: "composer.piCmdHotkeys" },
];

export interface ParsedUserBashDraft {
  command: string;
  excludeFromContext: boolean;
}

/**
 * Parses `pi`-style `!command` (included in LLM context) and `!!command` (excluded from context).
 * Returns `null` for ordinary drafts or bare `!` / `!!` without a command body.
 */
export function parseUserBashDraft(raw: string): ParsedUserBashDraft | null {
  const trimmed = raw.trim();
  if (!trimmed.startsWith("!")) return null;
  if (trimmed.startsWith("!!")) {
    const command = trimmed.slice(2).trim();
    return command.length > 0 ? { command, excludeFromContext: true } : null;
  }
  const command = trimmed.slice(1).trim();
  return command.length > 0 ? { command, excludeFromContext: false } : null;
}

/** Cycles reasoning effort across the model's supported levels (`Shift+Tab` in `pi`). */
export function nextReasoningEffort(current: ReasoningEffort, model?: ModelSpec): ReasoningEffort {
  const choices = availableReasoningEfforts(model);
  if (choices.length === 0) return "default";
  const idx = choices.indexOf(current);
  return choices[(idx + 1) % choices.length];
}

/**
 * Sanitizes a skill identifier into `pi`'s Agent Skills `[a-z0-9-]` slug format (max 64 chars),
 * matching Rust `system_skills::sanitize_skill_name` verbatim.
 */
export function sanitizeSkillSlug(raw: string): string {
  let out = "";
  let prevHyphen = true;
  for (let i = 0; i < raw.length; i += 1) {
    const code = raw.charCodeAt(i);
    const isDigit = code >= 48 && code <= 57;
    const isUpper = code >= 65 && code <= 90;
    const isLower = code >= 97 && code <= 122;
    if (isDigit || isLower || isUpper) {
      out += isUpper ? String.fromCharCode(code + 32) : raw[i];
      prevHyphen = false;
    } else if (!prevHyphen) {
      out += "-";
      prevHyphen = true;
    }
    if (out.length >= 64) break;
  }
  const trimmed = out.slice(0, 64).replace(/-+$/, "");
  return trimmed.length > 0 ? trimmed : "skill";
}

/** Filters `/skill:<query>` candidates across both managed presets and portable `.agents/skills`. */
export function filterSkillSlashMatches(
  query: string,
  presets: readonly Skill[],
  discovered: readonly PiDiscoveredSkill[],
): Array<{ id: string; name: string; description: string; scope: string; preset?: Skill }> {
  const q = query.trim().toLowerCase();
  const seen = new Set<string>();
  const out: Array<{ id: string; name: string; description: string; scope: string; preset?: Skill }> = [];
  for (const p of presets) {
    const slug = sanitizeSkillSlug(p.id);
    if (seen.has(slug)) continue;
    if (!q || slug.includes(q) || p.id.toLowerCase().includes(q) || p.title.toLowerCase().includes(q) || p.subtitle.toLowerCase().includes(q)) {
      seen.add(slug);
      out.push({ id: `managed:${p.id}`, name: slug, description: p.subtitle || p.title, scope: "managed", preset: p });
    }
  }
  for (const d of discovered) {
    const key = d.name.toLowerCase();
    if (seen.has(key)) continue;
    if (!q || key.includes(q) || d.description.toLowerCase().includes(q)) {
      seen.add(key);
      out.push({ id: `portable:${d.scope}:${d.name}`, name: d.name, description: d.description, scope: d.scope });
    }
  }
  return out;
}

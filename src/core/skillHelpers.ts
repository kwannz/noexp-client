/**
 * 职责：技能标签与 slug 规范化、草稿非破坏性注入、输入框 `/` 与 `@` 触发词解析，以及三层优先级技能去重与查询排序。
 * 边界与依赖：归属 `src/core/` 纯函数层，仅依赖 `@/core/bindings` 类型，零副作用。
 * 核心不变量/约束：技能同名覆盖严格遵循 `Managed > Portable > System`；行首 `/` 支持 `/skill:` 且排除路径与 URL；查询单趟评分不重复小写化。
 */
import type { Skill, SystemSkillKind, SystemSkillSummary } from "@/core/bindings";

export function normalizeEntityTag(raw: string): string | null {
  const cleaned = raw
    .trim()
    .toLowerCase()
    .replace(/\s+/g, "-")
    .replace(/[^a-z0-9_\u4e00-\u9fff-]/g, "");
  return cleaned.length > 0 ? cleaned.slice(0, 32) : null;
}

/**
 * Safely injects a skill's checklist/summary into the composer draft without ever
 * overwriting existing user text.
 */
export function mergeSkillIntoDraft(
  currentDraft: string,
  skill: Pick<Skill, "title" | "subtitle" | "checklist">,
): { nextDraft: string; mode: "populated" | "appended" } {
  const lines: string[] = [`[${skill.title}]`];
  if (skill.checklist.length > 0) {
    skill.checklist.forEach((item, idx) => {
      const trimmed = item.trim();
      if (trimmed) lines.push(`${idx + 1}. ${trimmed}`);
    });
  } else if (skill.subtitle.trim()) {
    lines.push(skill.subtitle.trim());
  }
  const block = lines.join("\n");
  if (!currentDraft.trim()) {
    return { nextDraft: `${block}\n\n`, mode: "populated" };
  }
  return {
    nextDraft: `${currentDraft.trimEnd()}\n\n${block}`,
    mode: "appended",
  };
}

/** The `@` or `/` token the caret is in, with the text it covers. */
export interface ComposerTrigger {
  marker: "@" | "/";
  query: string;
  start: number;
  end: number;
}

const MULTI_WORD_SLASH_PREFIXES = new Set(["workflow"]);

/**
 * CREAO-03: a `/` that starts a line (after indentation) opens skills and commands; paths, URLs and
 * inline slashes stay draft text. An `@` after whitespace opens mentions.
 */
export function findComposerTrigger(text: string, caret = text.length): ComposerTrigger | null {
  const before = text.slice(0, caret);
  const slash = /(?:^|\n)[\t ]*\/([\p{L}\p{N}_-]+ [\p{L}\p{N}_-]*|[\p{L}\p{N}_:-]*)$/u.exec(before);
  if (slash) {
    const query = slash[1];
    const spaceIdx = query.indexOf(" ");
    if (spaceIdx === -1 || MULTI_WORD_SLASH_PREFIXES.has(query.slice(0, spaceIdx).toLowerCase())) {
      return { marker: "/", query, start: caret - query.length - 1, end: caret };
    }
  }
  const at = /(?:^|\s)@([^\s@]*)$/.exec(before);
  if (at) return { marker: "@", query: at[1], start: caret - at[1].length - 1, end: caret };
  return null;
}

/** One skill search for the composer, the quick picker and the skills library. */
export function matchesSkillQuery(skill: Skill, query: string): boolean {
  const needle = query.trim().toLowerCase();
  if (!needle) return true;
  return [skill.id, skill.title, skill.subtitle, skill.category, skill.recommendedRole ?? "",
    skill.systemPrompt, ...skill.tags, ...skill.checklist].some((value) => value.toLowerCase().includes(needle));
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

export function partitionSkillsByPriority<
  TPortable extends { name: string; scope: string },
>(
  presets: ReadonlyArray<Pick<Skill, "id">>,
  discoveredSkills: ReadonlyArray<TPortable>,
  systemSkills: ReadonlyArray<SystemSkillSummary>,
): {
  managedSlugs: Set<string>;
  portableSkills: TPortable[];
  availableSystemSkills: SystemSkillSummary[];
} {
  const managedSlugs = new Set(presets.map((p) => sanitizeSkillSlug(p.id)));
  const portableSlugs = new Set<string>();
  const portableSkills: TPortable[] = [];
  for (const d of discoveredSkills) {
    if (d.scope === "managed") continue;
    const slug = sanitizeSkillSlug(d.name);
    if (managedSlugs.has(slug) || portableSlugs.has(slug)) continue;
    portableSlugs.add(slug);
    portableSkills.push(d);
  }
  const availableSystemSkills = systemSkills.filter((s) => {
    const slug = sanitizeSkillSlug(s.id);
    return !managedSlugs.has(slug) && !portableSlugs.has(slug);
  });
  return { managedSlugs, portableSkills, availableSystemSkills };
}

const SYSTEM_SKILL_KIND_ORDER: Record<SystemSkillKind, number> = {
  orchestrator: 0,
  task: 1,
  principle: 2,
};

export function stripSkillQueryPrefix(rawQuery: string): string {
  const trimmed = rawQuery.trim().toLowerCase();
  if (trimmed.startsWith("/skill:")) return trimmed.slice("/skill:".length).trim();
  if (trimmed.startsWith("skill:")) return trimmed.slice("skill:".length).trim();
  return trimmed;
}

export function matchesSystemSkillQuery(skill: SystemSkillSummary, rawQuery: string): boolean {
  const needle = stripSkillQueryPrefix(rawQuery);
  if (!needle) return true;
  return [
    skill.id,
    skill.name,
    skill.description,
    skill.category,
    skill.kind,
    skill.slashCommand,
  ].some((value) => value.toLowerCase().includes(needle));
}

export function filterAndSortSystemSkills(
  skills: ReadonlyArray<SystemSkillSummary>,
  rawQuery: string,
  limit?: number,
): SystemSkillSummary[] {
  const needle = stripSkillQueryPrefix(rawQuery);
  const scored: Array<{ skill: SystemSkillSummary; rank: number; kindRank: number }> = [];
  for (const skill of skills) {
    const kindRank = SYSTEM_SKILL_KIND_ORDER[skill.kind];
    let rank: number;
    if (!needle) {
      rank = kindRank;
    } else {
      const id = skill.id.toLowerCase();
      const name = skill.name.toLowerCase();
      if (id === needle || name === needle) rank = 0;
      else if (id.startsWith(needle) || name.startsWith(needle)) rank = 1;
      else if (id.includes(needle) || name.includes(needle)) rank = 2;
      else if (matchesSystemSkillQuery(skill, rawQuery)) rank = 3 + kindRank;
      else continue;
    }
    scored.push({ skill, rank, kindRank });
  }
  scored.sort((a, b) => a.rank - b.rank || a.kindRank - b.kindRank || a.skill.name.localeCompare(b.skill.name));
  const bounded = typeof limit === "number" ? scored.slice(0, limit) : scored;
  return bounded.map((entry) => entry.skill);
}

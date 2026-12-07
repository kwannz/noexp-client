import type { Skill } from "@/core/bindings";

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
  const slash = /(?:^|\n)[\t ]*\/([\p{L}\p{N}_-]+ [\p{L}\p{N}_-]*|[\p{L}\p{N}_-]*)$/u.exec(before);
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

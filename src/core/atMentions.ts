import type { DirectDelegation } from "@/core/bindings";
import type { TranslationKey } from "@/core/i18n";

export interface M6RoleCardMeta {
  roleId: string;
  nameKey: TranslationKey;
  descKey: TranslationKey;
  capsKey: TranslationKey;
  requiresCapability: "browser" | "ssh" | null;
  aliases: readonly string[];
}

/**
 * Canonical M6 8-role table (`docs/execution-manual.md@34ff896`).
 * Localized labels, 1-line responsibilities, and capabilities live in 3-language i18n dictionaries.
 */
export const M6_ROLE_CARDS: readonly M6RoleCardMeta[] = [
  {
    roleId: "researcher",
    nameKey: "m6.role.researcher.name",
    descKey: "m6.role.researcher.desc",
    capsKey: "m6.role.researcher.caps",
    requiresCapability: "browser",
    aliases: ["researcher", "研究员", "研究員", "调研"],
  },
  {
    roleId: "research_scientist",
    nameKey: "m6.role.research_scientist.name",
    descKey: "m6.role.research_scientist.desc",
    capsKey: "m6.role.research_scientist.caps",
    requiresCapability: "browser",
    aliases: ["research_scientist", "researchscientist", "研究科学家", "研究科學家", "科研"],
  },
  {
    roleId: "software_engineer",
    nameKey: "m6.role.software_engineer.name",
    descKey: "m6.role.software_engineer.desc",
    capsKey: "m6.role.software_engineer.caps",
    requiresCapability: null,
    aliases: ["software_engineer", "softwareengineer", "软件工程师", "軟體工程師", "开发"],
  },
  {
    roleId: "builder",
    nameKey: "m6.role.builder.name",
    descKey: "m6.role.builder.desc",
    capsKey: "m6.role.builder.caps",
    requiresCapability: null,
    aliases: ["builder", "构建者", "構建者", "构建"],
  },
  {
    roleId: "operator",
    nameKey: "m6.role.operator.name",
    descKey: "m6.role.operator.desc",
    capsKey: "m6.role.operator.caps",
    requiresCapability: "ssh",
    aliases: ["operator", "操作员", "操作員", "操作"],
  },
  {
    roleId: "operations_specialist",
    nameKey: "m6.role.operations_specialist.name",
    descKey: "m6.role.operations_specialist.desc",
    capsKey: "m6.role.operations_specialist.caps",
    requiresCapability: "ssh",
    aliases: ["operations_specialist", "operationsspecialist", "运维专家", "維運專家", "运营"],
  },
  {
    roleId: "verifier",
    nameKey: "m6.role.verifier.name",
    descKey: "m6.role.verifier.desc",
    capsKey: "m6.role.verifier.caps",
    requiresCapability: null,
    aliases: ["verifier", "审核员", "審核員", "验收"],
  },
  {
    roleId: "general",
    nameKey: "m6.role.general.name",
    descKey: "m6.role.general.desc",
    capsKey: "m6.role.general.caps",
    requiresCapability: null,
    aliases: ["general", "generalassistant", "通用助手", "通用"],
  },
];

export interface KnownSkillRef {
  id: string;
  title: string;
}

export interface ParsedAtMentions {
  directDelegations: DirectDelegation[];
  preloadSkills: string[];
  cleanedText: string;
}

function normalizeTokenKey(raw: string): string {
  return raw.trim().toLowerCase().replace(/[\s_-]+/g, "");
}

function matchRoleToken(token: string): string | null {
  const norm = normalizeTokenKey(token);
  if (!norm) return null;
  for (const card of M6_ROLE_CARDS) {
    if (normalizeTokenKey(card.roleId) === norm) {
      return card.roleId;
    }
    for (const alias of card.aliases) {
      if (normalizeTokenKey(alias) === norm) {
        return card.roleId;
      }
    }
  }
  return null;
}

function matchSkillToken(
  token: string,
  knownSkills: ReadonlyArray<KnownSkillRef>,
): string | null {
  const trimmed = token.trim();
  if (!trimmed) return null;
  if (trimmed.toLowerCase().startsWith("skill:")) {
    const explicit = trimmed.slice("skill:".length).trim();
    return explicit || null;
  }
  const norm = normalizeTokenKey(trimmed);
  for (const sk of knownSkills) {
    if (
      normalizeTokenKey(sk.id) === norm ||
      normalizeTokenKey(sk.title) === norm
    ) {
      return sk.id;
    }
  }
  return null;
}

/**
 * Formats an atomic role mention token (`@研究员` or `@Researcher`, collapsing spaces so it stays atomic).
 */
export function formatAtomicRoleToken(localizedName: string): string {
  const compact = localizedName.trim().replace(/\s+/g, "");
  return `@${compact}`;
}

/**
 * Parses `@role` and `@skill` mentions in composer text per M6 rules:
 * - 0 role mentions -> `directDelegations: []` (normal main model run).
 * - 1 role mention -> `[{ roleId, task }]` where `task` is the full text minus the tag.
 * - N role mentions -> each mention owns the text after it up to the next role mention.
 * - `@skill` mentions are returned in `preloadSkills` for single-turn body preloading.
 */
export function parseAtMentions(
  text: string,
  knownSkills: ReadonlyArray<KnownSkillRef> = [],
): ParsedAtMentions {
  const roleHits: Array<{ roleId: string; start: number; end: number }> = [];
  const preloadSkills: string[] = [];
  const tokenRe = /(^|\s)@([^\s@]+)/g;

  let match: RegExpExecArray | null;
  while ((match = tokenRe.exec(text)) !== null) {
    const leadingLen = match[1].length;
    const tokenStart = match.index + leadingLen;
    const tokenEnd = match.index + match[0].length;
    const rawName = match[2];

    const roleId = matchRoleToken(rawName);
    if (roleId) {
      roleHits.push({ roleId, start: tokenStart, end: tokenEnd });
      continue;
    }
    const skillName = matchSkillToken(rawName, knownSkills);
    if (skillName && !preloadSkills.includes(skillName)) {
      preloadSkills.push(skillName);
    }
  }

  const removeRange = (
    src: string,
    ranges: ReadonlyArray<{ start: number; end: number }>,
  ): string => {
    let out = "";
    let cursor = 0;
    for (const r of ranges) {
      out += src.slice(cursor, r.start);
      cursor = r.end;
    }
    out += src.slice(cursor);
    return out.replace(/\s+/g, " ").trim();
  };

  const cleanedText = removeRange(text, roleHits);

  if (roleHits.length === 0) {
    return { directDelegations: [], preloadSkills, cleanedText };
  }

  if (roleHits.length === 1) {
    return {
      directDelegations: [
        {
          roleId: roleHits[0].roleId,
          task: cleanedText,
        },
      ],
      preloadSkills,
      cleanedText,
    };
  }

  const directDelegations: DirectDelegation[] = roleHits.map((hit, idx) => {
    const nextStart =
      idx + 1 < roleHits.length ? roleHits[idx + 1].start : text.length;
    const slice = text.slice(hit.end, nextStart).replace(/\s+/g, " ").trim();
    return {
      roleId: hit.roleId,
      task: slice || cleanedText,
    };
  });

  return { directDelegations, preloadSkills, cleanedText };
}

/**
 * Deletes an atomic `@Role` token immediately preceding `cursorPos` on Backspace.
 * Returns the updated string and new cursor position, or `null` if cursor is not right after a role token.
 */
export function removeAtomicRoleTokenBeforeCursor(
  text: string,
  cursorPos: number,
): { nextValue: string; nextCursor: number } | null {
  const before = text.slice(0, cursorPos);
  const trailingMatch = /(^|\s)(@[^\s@]+)\s?$/.exec(before);
  if (!trailingMatch) return null;
  const rawToken = trailingMatch[2].slice(1);
  if (!matchRoleToken(rawToken)) return null;
  const tokenStart = before.length - trailingMatch[0].length + trailingMatch[1].length;
  const nextValue = `${text.slice(0, tokenStart)}${text.slice(cursorPos)}`;
  return { nextValue, nextCursor: tokenStart };
}

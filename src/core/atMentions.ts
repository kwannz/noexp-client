/**
 * 职责：解析输入框 `@角色` 与 `@技能` 提及语法（M6 8 角色表、单/多角色任务切片与原子回退删除）。
 * 边界与依赖：归属 `src/core/` 纯解析层，仅依赖 `@/core/bindings` 与 `@/core/i18n` 类型。
 * 核心不变量/约束：单角色提及委派整段去标签文本；多角色提及按顺序切片各自区间；未知 `@` 保留为普通文本。
 */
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

export const M6_ROLE_CARDS: readonly M6RoleCardMeta[] = [
  { roleId: "researcher", nameKey: "m6.role.researcher.name", descKey: "m6.role.researcher.desc", capsKey: "m6.role.researcher.caps", requiresCapability: "browser", aliases: ["researcher", "研究员", "研究員", "调研"] },
  { roleId: "research_scientist", nameKey: "m6.role.research_scientist.name", descKey: "m6.role.research_scientist.desc", capsKey: "m6.role.research_scientist.caps", requiresCapability: "browser", aliases: ["research_scientist", "researchscientist", "研究科学家", "研究科學家", "科研"] },
  { roleId: "software_engineer", nameKey: "m6.role.software_engineer.name", descKey: "m6.role.software_engineer.desc", capsKey: "m6.role.software_engineer.caps", requiresCapability: null, aliases: ["software_engineer", "softwareengineer", "软件工程师", "軟體工程師", "开发"] },
  { roleId: "builder", nameKey: "m6.role.builder.name", descKey: "m6.role.builder.desc", capsKey: "m6.role.builder.caps", requiresCapability: null, aliases: ["builder", "构建者", "構建者", "构建"] },
  { roleId: "operator", nameKey: "m6.role.operator.name", descKey: "m6.role.operator.desc", capsKey: "m6.role.operator.caps", requiresCapability: "ssh", aliases: ["operator", "操作员", "操作員", "操作"] },
  { roleId: "operations_specialist", nameKey: "m6.role.operations_specialist.name", descKey: "m6.role.operations_specialist.desc", capsKey: "m6.role.operations_specialist.caps", requiresCapability: "ssh", aliases: ["operations_specialist", "operationsspecialist", "运维专家", "維運專家", "运营"] },
  { roleId: "verifier", nameKey: "m6.role.verifier.name", descKey: "m6.role.verifier.desc", capsKey: "m6.role.verifier.caps", requiresCapability: null, aliases: ["verifier", "审核员", "審核員", "验收"] },
  { roleId: "general", nameKey: "m6.role.general.name", descKey: "m6.role.general.desc", capsKey: "m6.role.general.caps", requiresCapability: null, aliases: ["general", "generalassistant", "通用助手", "通用"] },
];

export interface KnownSkillRef {
  id: string;
  title: string;
  explicitOnly?: boolean;
}

export interface ParsedAtMentions {
  directDelegations: DirectDelegation[];
  preloadSkills: string[];
  cleanedText: string;
}

const normalizeTokenKey = (raw: string): string => raw.trim().toLowerCase().replace(/[\s_-]+/g, "");

function matchRoleToken(token: string): string | null {
  const norm = normalizeTokenKey(token);
  if (!norm) return null;
  for (const card of M6_ROLE_CARDS) {
    if (normalizeTokenKey(card.roleId) === norm || card.aliases.some((alias) => normalizeTokenKey(alias) === norm)) {
      return card.roleId;
    }
  }
  return null;
}

function matchSkillToken(token: string, knownSkills: ReadonlyArray<KnownSkillRef>): string | null {
  const trimmed = token.trim();
  if (!trimmed) return null;
  const explicit = trimmed.toLowerCase().startsWith("skill:");
  const target = explicit ? trimmed.slice("skill:".length).trim() : trimmed;
  if (!target) return null;
  const norm = normalizeTokenKey(target);
  if (!norm) return explicit ? target : null;
  const hit = knownSkills.find(
    (sk) => (explicit || !sk.explicitOnly) && (normalizeTokenKey(sk.id) === norm || normalizeTokenKey(sk.title) === norm),
  );
  return hit?.id ?? (explicit ? target : null);
}

export function formatAtomicRoleToken(localizedName: string): string {
  return `@${localizedName.trim().replace(/\s+/g, "")}`;
}

export function parseAtMentions(text: string, knownSkills: ReadonlyArray<KnownSkillRef> = []): ParsedAtMentions {
  const roleHits: Array<{ roleId: string; start: number; end: number }> = [];
  const preloadSkills: string[] = [];
  const tokenRe = /(^|\s)@([^\s@]+)/g;
  let match: RegExpExecArray | null;

  while ((match = tokenRe.exec(text)) !== null) {
    const tokenStart = match.index + match[1].length;
    const tokenEnd = match.index + match[0].length;
    const roleId = matchRoleToken(match[2]);
    if (roleId) {
      roleHits.push({ roleId, start: tokenStart, end: tokenEnd });
      continue;
    }
    const skillName = matchSkillToken(match[2], knownSkills);
    if (skillName && !preloadSkills.includes(skillName)) preloadSkills.push(skillName);
  }

  let out = "";
  let cursor = 0;
  for (const r of roleHits) {
    out += text.slice(cursor, r.start);
    cursor = r.end;
  }
  const cleanedText = `${out}${text.slice(cursor)}`.replace(/\s+/g, " ").trim();

  if (roleHits.length === 0) return { directDelegations: [], preloadSkills, cleanedText };
  if (roleHits.length === 1) return { directDelegations: [{ roleId: roleHits[0].roleId, task: cleanedText }], preloadSkills, cleanedText };

  const directDelegations: DirectDelegation[] = roleHits.map((hit, idx) => {
    const nextStart = idx + 1 < roleHits.length ? roleHits[idx + 1].start : text.length;
    const slice = text.slice(hit.end, nextStart).replace(/\s+/g, " ").trim();
    return { roleId: hit.roleId, task: slice || cleanedText };
  });
  return { directDelegations, preloadSkills, cleanedText };
}

export function removeAtomicRoleTokenBeforeCursor(text: string, cursorPos: number): { nextValue: string; nextCursor: number } | null {
  const before = text.slice(0, cursorPos);
  const trailingMatch = /(^|\s)(@[^\s@]+)\s?$/.exec(before);
  if (!trailingMatch || !matchRoleToken(trailingMatch[2].slice(1))) return null;
  const tokenStart = before.length - trailingMatch[0].length + trailingMatch[1].length;
  return { nextValue: `${text.slice(0, tokenStart)}${text.slice(cursorPos)}`, nextCursor: tokenStart };
}

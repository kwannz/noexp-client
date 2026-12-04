/**
 * 职责：子代理角色标识归一化、多语言翻译键映射与徽章色调映射。
 * 边界与依赖：归属 `src/core/`，仅依赖 `@/core/i18n` 类型，供聊天卡片、角色管理与任务看板复用。
 * 核心不变量/约束：内置别名归一化到标准角色 ID，未知自定义角色原样保留。
 */
import type { TranslateFn, TranslationKey } from "@/core/i18n";

export const BUILTIN_DELEGATE_ROLES = ["researcher", "operator", "builder", "verifier", "general"] as const;
export const SPECIALIST_ROLE_IDS = [
  "researcher", "builder", "operator", "verifier", "general",
  "research_scientist", "software_engineer", "operations_specialist",
] as const;

export type BuiltInDelegateRole = (typeof BUILTIN_DELEGATE_ROLES)[number];
export type SpecialistRoleId = (typeof SPECIALIST_ROLE_IDS)[number];
export type DelegateRoleBadgeVariant = "neutral" | "warm" | "cool" | "emerald" | "danger";

const ROLE_ALIASES: Record<string, string> = {
  research_scientist: "research_scientist", "research-scientist": "research_scientist", scientist: "research_scientist",
  "科研": "research_scientist", "科研专家": "research_scientist", "科研專家": "research_scientist",
  software_engineer: "software_engineer", "software-engineer": "software_engineer", engineer: "software_engineer",
  swe: "software_engineer", dev: "software_engineer", "开发": "software_engineer", "開發": "software_engineer",
  "研发工程师": "software_engineer", "研發工程師": "software_engineer",
  operations_specialist: "operations_specialist", "operations-specialist": "operations_specialist", ops: "operations_specialist",
  "运营": "operations_specialist", "營運": "operations_specialist", "运营专家": "operations_specialist", "營運專家": "operations_specialist",
  "运维": "operations_specialist", "運維": "operations_specialist", "运维专家": "operations_specialist", "運維專家": "operations_specialist",
  research: "researcher", researcher: "researcher", "调研": "researcher", "調研": "researcher",
  operate: "operator", operator: "operator", "操作": "operator",
  build: "builder", builder: "builder", "构建": "builder", "構建": "builder",
  verify: "verifier", verifier: "verifier", "验收": "verifier", "驗收": "verifier",
  general: "general", "通用": "general",
};

const ROLE_KEYS: Record<string, TranslationKey> = {
  root: "delegate.role.root",
  researcher: "delegate.role.researcher",
  operator: "delegate.role.operator",
  builder: "delegate.role.builder",
  verifier: "delegate.role.verifier",
  general: "delegate.role.general",
  research_scientist: "delegate.role.research_scientist",
  software_engineer: "delegate.role.software_engineer",
  operations_specialist: "delegate.role.operations_specialist",
  assistant: "delegate.role.assistant",
};

const ROLE_BADGES: Record<string, DelegateRoleBadgeVariant> = {
  researcher: "cool",
  research_scientist: "cool",
  operator: "warm",
  operations_specialist: "warm",
  verifier: "warm",
  builder: "emerald",
  software_engineer: "emerald",
};

export function normalizeDelegateRole(rawRole: string | null | undefined, isRoot = false): string {
  if (!rawRole || !rawRole.trim()) return isRoot ? "root" : "general";
  const cleaned = rawRole.trim().toLowerCase().replace(/^role:/, "").replace(/^delegate:/, "").split(/[:#@/]/)[0].trim();
  if (cleaned === "assistant" && isRoot) return "root";
  return ROLE_ALIASES[cleaned] ?? (cleaned || (isRoot ? "root" : "general"));
}

export function getDelegateRoleKey(role: string | null | undefined): TranslationKey | null {
  return role ? (ROLE_KEYS[role] ?? null) : null;
}

export function formatDelegateRoleLabel(t: TranslateFn, rawRole: string | null | undefined, isRoot = false): string {
  const normalized = normalizeDelegateRole(rawRole, isRoot);
  const key = getDelegateRoleKey(normalized);
  return key ? t(key) : normalized;
}

export function getDelegateRoleBadgeVariant(role: string | null | undefined): DelegateRoleBadgeVariant {
  return (role && ROLE_BADGES[role]) || "neutral";
}

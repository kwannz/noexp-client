import type { TranslateFn, TranslationKey } from "@/core/i18n";

export const BUILTIN_DELEGATE_ROLES = [
  "researcher",
  "operator",
  "builder",
  "verifier",
  "general",
] as const;

export const SPECIALIST_ROLE_IDS = [
  "researcher",
  "builder",
  "operator",
  "verifier",
  "general",
  "research_scientist",
  "software_engineer",
  "operations_specialist",
] as const;

export type BuiltInDelegateRole = (typeof BUILTIN_DELEGATE_ROLES)[number];
export type SpecialistRoleId = (typeof SPECIALIST_ROLE_IDS)[number];

export type DelegateRoleBadgeVariant =
  | "neutral"
  | "warm"
  | "cool"
  | "emerald"
  | "danger";

export function isBuiltInDelegateRole(
  role: string | null | undefined,
): role is BuiltInDelegateRole {
  if (!role) return false;
  return (BUILTIN_DELEGATE_ROLES as readonly string[]).includes(role);
}

/**
 * Normalize role strings such as "builder", "builder:rework1", "role:verifier",
 * or Chinese labels into canonical role identifiers while preserving unknown custom roles.
 */
export function normalizeDelegateRole(
  rawRole: string | null | undefined,
  isRoot = false,
): string {
  if (!rawRole || !rawRole.trim()) {
    return isRoot ? "root" : "general";
  }
  const cleaned = rawRole
    .trim()
    .toLowerCase()
    .replace(/^role:/, "")
    .replace(/^delegate:/, "")
    .split(/[:#@/]/)[0]
    .trim();

  if (
    cleaned === "research_scientist" ||
    cleaned === "research-scientist" ||
    cleaned === "scientist" ||
    cleaned === "科研" ||
    cleaned === "科研专家" ||
    cleaned === "科研專家"
  ) {
    return "research_scientist";
  }
  if (
    cleaned === "software_engineer" ||
    cleaned === "software-engineer" ||
    cleaned === "engineer" ||
    cleaned === "swe" ||
    cleaned === "dev" ||
    cleaned === "开发" ||
    cleaned === "開發" ||
    cleaned === "研发工程师" ||
    cleaned === "研發工程師"
  ) {
    return "software_engineer";
  }
  if (
    cleaned === "operations_specialist" ||
    cleaned === "operations-specialist" ||
    cleaned === "ops" ||
    cleaned === "运营" ||
    cleaned === "營運" ||
    cleaned === "运营专家" ||
    cleaned === "營運專家" ||
    cleaned === "运维" ||
    cleaned === "運維" ||
    cleaned === "运维专家" ||
    cleaned === "運維專家"
  ) {
    return "operations_specialist";
  }
  if (
    cleaned === "research" ||
    cleaned === "researcher" ||
    cleaned === "调研" ||
    cleaned === "調研"
  ) {
    return "researcher";
  }
  if (cleaned === "operate" || cleaned === "operator" || cleaned === "操作") {
    return "operator";
  }
  if (
    cleaned === "build" ||
    cleaned === "builder" ||
    cleaned === "构建" ||
    cleaned === "構建"
  ) {
    return "builder";
  }
  if (
    cleaned === "verify" ||
    cleaned === "verifier" ||
    cleaned === "验收" ||
    cleaned === "驗收"
  ) {
    return "verifier";
  }
  if (cleaned === "general" || cleaned === "通用") {
    return "general";
  }
  if (cleaned === "assistant" && isRoot) {
    return "root";
  }
  return cleaned || (isRoot ? "root" : "general");
}

export function getDelegateRoleKey(
  role: string | null | undefined,
): TranslationKey | null {
  switch (role) {
    case "root":
      return "delegate.role.root";
    case "researcher":
      return "delegate.role.researcher";
    case "operator":
      return "delegate.role.operator";
    case "builder":
      return "delegate.role.builder";
    case "verifier":
      return "delegate.role.verifier";
    case "general":
      return "delegate.role.general";
    case "research_scientist":
      return "delegate.role.research_scientist";
    case "software_engineer":
      return "delegate.role.software_engineer";
    case "operations_specialist":
      return "delegate.role.operations_specialist";
    case "assistant":
      return "delegate.role.assistant";
    default:
      return null;
  }
}

export function formatDelegateRoleLabel(
  t: TranslateFn,
  rawRole: string | null | undefined,
  isRoot = false,
): string {
  const normalized = normalizeDelegateRole(rawRole, isRoot);
  const key = getDelegateRoleKey(normalized);
  return key ? t(key) : normalized;
}

export function getDelegateRoleBadgeVariant(
  role: string | null | undefined,
): DelegateRoleBadgeVariant {
  switch (role) {
    case "researcher":
    case "research_scientist":
      return "cool";
    case "operator":
    case "operations_specialist":
      return "warm";
    case "builder":
    case "software_engineer":
      return "emerald";
    case "verifier":
      return "warm";
    case "general":
    case "root":
    case "assistant":
    default:
      return "neutral";
  }
}

/**
 * 职责：技能草稿构造、校验、筛选标签提取以及 JSON/Markdown 双向导入导出的纯函数逻辑。
 * 边界与依赖：仅依赖 `@/core/bindings`、`@/core/errors` 与 `@/core/skillHelpers`，零副作用、零跨特性依赖。
 * 核心不变量/约束：外部导入输入全部经类型守卫（`isRecord`）严格窄化，零 `as` 断言；缺少标题或系统指令的条目静默跳过并在全空时返回可读错误。
 */
import type { Skill, SkillCategory } from "@/core/bindings";
import { parseAppError } from "@/core/errors";
import { matchesSkillQuery, normalizeEntityTag } from "@/core/skillHelpers";

export type SkillCategoryFilter = "all" | SkillCategory;

export const EDITABLE_SKILL_CATEGORIES: ReadonlyArray<SkillCategory> = [
  "research",
  "development",
  "operations",
  "analysis",
  "general",
  "custom",
];

export const SKILL_CATEGORIES: ReadonlyArray<SkillCategoryFilter> = ["all", ...EDITABLE_SKILL_CATEGORIES];

function isRecord(val: unknown): val is Record<string, unknown> {
  return typeof val === "object" && val !== null && !Array.isArray(val);
}

export function isSkillCategory(raw: unknown): raw is SkillCategory {
  return (
    raw === "general" ||
    raw === "research" ||
    raw === "development" ||
    raw === "operations" ||
    raw === "analysis" ||
    raw === "custom"
  );
}

export function createBlankSkillDraft(): Skill {
  return {
    id: `skill-${Date.now().toString(36)}`,
    title: "",
    subtitle: "",
    icon: "sparkles",
    systemPrompt: "",
    enabledTools: [],
    defaultModel: "",
    category: "custom",
    tags: [],
    version: "1.0.0",
    recommendedRole: null,
    allowedTools: [],
    checklist: [],
    usageCount: 0,
    updatedAt: new Date().toISOString(),
  };
}

export function duplicateSkillAsCustom(source: Skill): Skill {
  return {
    ...source,
    id: `skill-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
    title: `${source.title} (Copy)`,
    category: source.category === "general" ? "custom" : source.category,
    tags: [...source.tags],
    enabledTools: [...source.enabledTools],
    allowedTools: [...source.allowedTools],
    checklist: [...source.checklist],
    usageCount: 0,
    updatedAt: new Date().toISOString(),
  };
}

export function validateSkillDraft(draft: Skill): string | null {
  if (!draft.title.trim()) return "Skill title is required";
  if (!draft.systemPrompt.trim()) return "System instructions are required";
  return null;
}

export function filterSkills(
  skills: ReadonlyArray<Skill>,
  filter: { category?: SkillCategoryFilter; tag?: string | null; query?: string },
): Skill[] {
  const cat = filter.category ?? "all";
  const tag = filter.tag?.trim().toLowerCase() ?? "";
  const q = filter.query?.trim().toLowerCase() ?? "";
  return skills.filter((skill) => {
    if (cat !== "all" && skill.category !== cat) return false;
    if (tag && !skill.tags.some((t) => t.toLowerCase() === tag)) return false;
    return matchesSkillQuery(skill, q);
  });
}

export function collectAllSkillTags(skills: ReadonlyArray<Skill>): string[] {
  const set = new Set<string>();
  for (const s of skills) {
    for (const tag of s.tags) {
      const norm = normalizeEntityTag(tag);
      if (norm) set.add(norm);
    }
  }
  return Array.from(set).sort();
}

export function exportSkillsToJson(skills: ReadonlyArray<Skill>): string {
  return JSON.stringify(skills, null, 2);
}

export function exportSkillsToMarkdown(skills: ReadonlyArray<Skill>): string {
  return skills
    .map((s) => {
      const lines = [
        `# ${s.title}`,
        `- id: ${s.id}`,
        `- subtitle: ${s.subtitle}`,
        `- category: ${s.category}`,
        `- version: ${s.version}`,
        `- tags: ${s.tags.join(", ")}`,
        `- recommended_role: ${s.recommendedRole ?? ""}`,
        "",
        "## System Prompt",
        s.systemPrompt.trim(),
      ];
      if (s.checklist.length > 0) {
        lines.push("", "## Checklist", ...s.checklist.map((item) => `- ${item}`));
      }
      return lines.join("\n");
    })
    .join("\n\n---\n\n");
}

function trimmedStr(val: unknown): string {
  return typeof val === "string" ? val.trim() : "";
}

function normalizeImportedPreset(raw: Record<string, unknown>, idx: number): Skill | null {
  const title = trimmedStr(raw.title);
  const systemPrompt = trimmedStr(raw.systemPrompt) || trimmedStr(raw.system_prompt);
  if (!title || !systemPrompt) return null;

  const rawTags = Array.isArray(raw.tags) ? raw.tags : [];
  const tags = Array.from(
    new Set(
      rawTags
        .filter((t): t is string => typeof t === "string")
        .map(normalizeEntityTag)
        .filter((t): t is string => t !== null),
    ),
  );
  const rawChecklist = Array.isArray(raw.checklist) ? raw.checklist : [];
  const checklist = rawChecklist
    .filter((c): c is string => typeof c === "string" && c.trim().length > 0)
    .map((c) => c.trim());
  const recRole = trimmedStr(raw.recommendedRole) || trimmedStr(raw.recommended_role) || null;

  return {
    id: trimmedStr(raw.id) || `imported-skill-${Date.now().toString(36)}-${idx}`,
    title,
    subtitle: trimmedStr(raw.subtitle),
    icon: trimmedStr(raw.icon) || "sparkles",
    systemPrompt,
    enabledTools: Array.isArray(raw.enabledTools)
      ? raw.enabledTools.filter((x): x is string => typeof x === "string")
      : [],
    defaultModel: trimmedStr(raw.defaultModel),
    category: isSkillCategory(raw.category) ? raw.category : "custom",
    tags,
    version: trimmedStr(raw.version) || "1.0.0",
    recommendedRole: recRole,
    allowedTools: Array.isArray(raw.allowedTools)
      ? raw.allowedTools.filter((x): x is string => typeof x === "string")
      : [],
    checklist,
    usageCount:
      typeof raw.usageCount === "number" && Number.isFinite(raw.usageCount)
        ? Math.max(0, Math.trunc(raw.usageCount))
        : 0,
    updatedAt: new Date().toISOString(),
  };
}

function parseMarkdownSkills(text: string): Skill[] {
  const sections = text.split(/\n---+\n/).map((s) => s.trim()).filter(Boolean);
  const out: Skill[] = [];
  for (let idx = 0; idx < sections.length; idx++) {
    const sec = sections[idx];
    const titleMatch = sec.match(/^#\s+(.+)$/m);
    const promptMatch = sec.match(/##\s*System Prompt\s*\n([\s\S]*?)(?=\n##\s+|$)/i);
    const systemPrompt = promptMatch ? promptMatch[1].trim() : "";
    if (!titleMatch || !systemPrompt) continue;

    const meta = (key: string) => sec.match(new RegExp(`^-\\s*${key}:\\s*(.*)$`, "mi"))?.[1]?.trim() ?? "";
    const checklistMatch = sec.match(/##\s*Checklist\s*\n([\s\S]*?)(?=\n##\s+|$)/i);
    const checklist = checklistMatch
      ? checklistMatch[1]
          .split("\n")
          .map((line) => line.replace(/^[-*\d.)\s]+/, "").trim())
          .filter(Boolean)
      : [];
    const tags = meta("tags")
      .split(",")
      .map(normalizeEntityTag)
      .filter((t): t is string => t !== null);

    const normalized = normalizeImportedPreset(
      {
        id: meta("id") || undefined,
        title: titleMatch[1].trim(),
        subtitle: meta("subtitle"),
        category: meta("category") || "custom",
        version: meta("version") || "1.0.0",
        tags,
        recommendedRole: meta("recommended_role") || null,
        systemPrompt,
        checklist,
      },
      idx,
    );
    if (normalized) out.push(normalized);
  }
  return out;
}

export function parseImportedSkills(
  rawText: string,
): { ok: true; skills: Skill[] } | { ok: false; error: string } {
  const trimmed = rawText.trim();
  if (!trimmed) return { ok: false, error: "Import payload is empty" };

  if (trimmed.startsWith("[") || trimmed.startsWith("{")) {
    try {
      const parsed: unknown = JSON.parse(trimmed);
      const list = Array.isArray(parsed) ? parsed : [parsed];
      const skills = list
        .map((item, idx) => (isRecord(item) ? normalizeImportedPreset(item, idx) : null))
        .filter((s): s is Skill => s !== null);
      if (skills.length === 0) {
        return { ok: false, error: "JSON contains no valid skills (title and systemPrompt required)" };
      }
      return { ok: true, skills };
    } catch (err) {
      return { ok: false, error: `Invalid JSON: ${parseAppError(err).message}` };
    }
  }

  const mdSkills = parseMarkdownSkills(trimmed);
  if (mdSkills.length === 0) {
    return { ok: false, error: "No valid Markdown skills found (expected '# Title' and '## System Prompt')" };
  }
  return { ok: true, skills: mdSkills };
}

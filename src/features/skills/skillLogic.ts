import type { ScenarioPreset, SkillCategory } from "@/core/bindings";
import { normalizeEntityTag } from "@/core/i18n/locales/goalP2Keys";

export type SkillCategoryFilter = "all" | SkillCategory;

export const SKILL_CATEGORIES: ReadonlyArray<SkillCategoryFilter> = [
  "all",
  "research",
  "development",
  "operations",
  "analysis",
  "general",
  "custom",
];

export const EDITABLE_SKILL_CATEGORIES: ReadonlyArray<SkillCategory> = [
  "research",
  "development",
  "operations",
  "analysis",
  "general",
  "custom",
];

export function createBlankSkillDraft(): ScenarioPreset {
  const now = new Date().toISOString();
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
    updatedAt: now,
  };
}

export function duplicateSkillAsCustom(source: ScenarioPreset): ScenarioPreset {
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

export function validateSkillDraft(draft: ScenarioPreset): string | null {
  if (!draft.title.trim()) return "Skill title is required";
  if (!draft.systemPrompt.trim()) return "System instructions are required";
  return null;
}

export function filterSkills(
  skills: ReadonlyArray<ScenarioPreset>,
  filter: {
    category?: SkillCategoryFilter;
    tag?: string | null;
    query?: string;
  },
): ScenarioPreset[] {
  const cat = filter.category ?? "all";
  const tag = filter.tag?.trim().toLowerCase() ?? "";
  const q = filter.query?.trim().toLowerCase() ?? "";

  return skills.filter((skill) => {
    if (cat !== "all" && skill.category !== cat) return false;
    if (tag && !skill.tags.some((t) => t.toLowerCase() === tag)) return false;
    if (q) {
      const haystacks = [
        skill.title,
        skill.subtitle,
        skill.category,
        skill.recommendedRole ?? "",
        skill.systemPrompt,
        ...skill.tags,
        ...skill.checklist,
      ];
      if (!haystacks.some((h) => h.toLowerCase().includes(q))) return false;
    }
    return true;
  });
}

export function collectAllSkillTags(
  skills: ReadonlyArray<ScenarioPreset>,
): string[] {
  const set = new Set<string>();
  for (const s of skills) {
    for (const tag of s.tags) {
      const norm = normalizeEntityTag(tag);
      if (norm) set.add(norm);
    }
  }
  return Array.from(set).sort();
}

export function exportSkillsToJson(
  skills: ReadonlyArray<ScenarioPreset>,
): string {
  return JSON.stringify(skills, null, 2);
}

export function exportSkillsToMarkdown(
  skills: ReadonlyArray<ScenarioPreset>,
): string {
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
        lines.push("", "## Checklist");
        for (const item of s.checklist) {
          lines.push(`- ${item}`);
        }
      }
      return lines.join("\n");
    })
    .join("\n\n---\n\n");
}

function asSkillCategory(raw: unknown): SkillCategory {
  if (
    raw === "general" ||
    raw === "research" ||
    raw === "development" ||
    raw === "operations" ||
    raw === "analysis" ||
    raw === "custom"
  ) {
    return raw;
  }
  return "custom";
}

function normalizeImportedPreset(
  raw: Record<string, unknown>,
  idx: number,
): ScenarioPreset | null {
  const title = typeof raw.title === "string" ? raw.title.trim() : "";
  const systemPrompt =
    typeof raw.systemPrompt === "string"
      ? raw.systemPrompt.trim()
      : typeof raw.system_prompt === "string"
        ? raw.system_prompt.trim()
        : "";
  if (!title || !systemPrompt) return null;

  const id =
    typeof raw.id === "string" && raw.id.trim()
      ? raw.id.trim()
      : `imported-skill-${Date.now().toString(36)}-${idx}`;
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

  const recRole =
    typeof raw.recommendedRole === "string" && raw.recommendedRole.trim()
      ? raw.recommendedRole.trim()
      : typeof raw.recommended_role === "string" && raw.recommended_role.trim()
        ? raw.recommended_role.trim()
        : null;

  return {
    id,
    title,
    subtitle: typeof raw.subtitle === "string" ? raw.subtitle.trim() : "",
    icon:
      typeof raw.icon === "string" && raw.icon.trim()
        ? raw.icon.trim()
        : "sparkles",
    systemPrompt,
    enabledTools: Array.isArray(raw.enabledTools)
      ? raw.enabledTools.filter((x): x is string => typeof x === "string")
      : [],
    defaultModel:
      typeof raw.defaultModel === "string" ? raw.defaultModel.trim() : "",
    category: asSkillCategory(raw.category),
    tags,
    version:
      typeof raw.version === "string" && raw.version.trim()
        ? raw.version.trim()
        : "1.0.0",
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

function parseMarkdownSkills(text: string): ScenarioPreset[] {
  const sections = text
    .split(/\n---+\n/)
    .map((s) => s.trim())
    .filter(Boolean);
  const out: ScenarioPreset[] = [];

  for (let idx = 0; idx < sections.length; idx++) {
    const sec = sections[idx];
    const titleMatch = sec.match(/^#\s+(.+)$/m);
    if (!titleMatch) continue;
    const title = titleMatch[1].trim();

    const meta = (key: string): string => {
      const m = sec.match(new RegExp(`^-\\s*${key}:\\s*(.*)$`, "mi"));
      return m ? m[1].trim() : "";
    };

    const promptMatch = sec.match(
      /##\s*System Prompt\s*\n([\s\S]*?)(?=\n##\s+|$)/i,
    );
    const checklistMatch = sec.match(
      /##\s*Checklist\s*\n([\s\S]*?)(?=\n##\s+|$)/i,
    );

    const systemPrompt = promptMatch ? promptMatch[1].trim() : "";
    if (!systemPrompt) continue;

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
        title,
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

/**
 * Parses imported skills from either JSON (array or single object) or Markdown.
 * Returns structured `{ ok, skills }` or `{ ok: false, error }`.
 */
export function parseImportedSkills(
  rawText: string,
): { ok: true; skills: ScenarioPreset[] } | { ok: false; error: string } {
  const trimmed = rawText.trim();
  if (!trimmed) {
    return { ok: false, error: "Import payload is empty" };
  }

  if (trimmed.startsWith("[") || trimmed.startsWith("{")) {
    try {
      const parsed: unknown = JSON.parse(trimmed);
      const list = Array.isArray(parsed) ? parsed : [parsed];
      const skills = list
        .map((item, idx) =>
          item && typeof item === "object"
            ? normalizeImportedPreset(item as Record<string, unknown>, idx)
            : null,
        )
        .filter((s): s is ScenarioPreset => s !== null);
      if (skills.length === 0) {
        return {
          ok: false,
          error: "JSON contains no valid skills (title and systemPrompt required)",
        };
      }
      return { ok: true, skills };
    } catch (err) {
      return {
        ok: false,
        error: `Invalid JSON: ${err instanceof Error ? err.message : String(err)}`,
      };
    }
  }

  const mdSkills = parseMarkdownSkills(trimmed);
  if (mdSkills.length === 0) {
    return {
      ok: false,
      error:
        "No valid Markdown skills found (expected '# Title' and '## System Prompt')",
    };
  }
  return { ok: true, skills: mdSkills };
}

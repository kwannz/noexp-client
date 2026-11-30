import type { ScenarioPreset } from "@/core/bindings";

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
  skill: Pick<ScenarioPreset, "title" | "subtitle" | "checklist">,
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

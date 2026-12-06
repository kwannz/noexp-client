/**
 * 职责：提供技能库左侧栏可直接预览与一键安装的内置技能模板（对齐 CREAO `/skills` 体验，且不污染空 SQLite 数据库）。
 * 边界与依赖：归属 `src/features/skills/`，仅依赖 `@/core/bindings` 与 `@/core/randomId`，零后端副作用。
 * 核心不变量/约束：模板仅存于前端内存，安装时生成新 UUID 写入 SQLite，保证 `store.list_skills()` 新库初始为空。
 */
import type { Skill, SkillCategory } from "@/core/bindings";
import { randomUuid } from "@/core/randomId";
import { createBlankSkillDraft } from "@/features/skills/skillLogic";

export interface SkillTemplate {
  templateId: string;
  title: string;
  subtitle: string;
  category: SkillCategory;
  version: string;
  recommendedRole: string | null;
  tags: string[];
  checklist: string[];
  systemPrompt: string;
}

export const STARTER_SKILL_TEMPLATES: readonly SkillTemplate[] = [
  {
    templateId: "tpl-code-review",
    title: "Code Review & Risk Audit",
    subtitle: "Review diffs for correctness, regressions, edge cases, and security boundaries",
    category: "development",
    version: "1.0.0",
    recommendedRole: "reviewer",
    tags: ["code-review", "security", "quality"],
    checklist: [
      "Identify concrete bugs, race conditions, or broken invariants",
      "Check error handling and input validation at system boundaries",
      "Suggest minimal, verifiable fixes with regression tests",
    ],
    systemPrompt:
      "Review the provided code or git diff critically. Prioritize real bugs, concurrency hazards, data loss, and security issues over style nitpicks. Cite exact file paths and line numbers, and propose minimal fixes with tests.",
  },
  {
    templateId: "tpl-research-brief",
    title: "Deep Research Brief",
    subtitle: "Synthesize sources, compare options, and produce an executive decision memo",
    category: "research",
    version: "1.0.0",
    recommendedRole: "researcher",
    tags: ["research", "comparison", "memo"],
    checklist: [
      "State the core question and decision criteria clearly",
      "Compare concrete options in a structured table with trade-offs",
      "Separate verified facts from assumptions and open questions",
    ],
    systemPrompt:
      "Produce a concise, evidence-based research brief. Compare alternatives using explicit criteria, cite concrete sources or observations, and conclude with a clear recommendation and risks.",
  },
  {
    templateId: "tpl-growth-copy",
    title: "Growth & Launch Copywriter",
    subtitle: "Draft crisp product launches, changelogs, and channel-specific growth copy",
    category: "operations",
    version: "1.0.0",
    recommendedRole: "writer",
    tags: ["marketing", "launch", "copy"],
    checklist: [
      "Lead with concrete user value rather than vague buzzwords",
      "Include specific numbers, workflows, or before/after comparisons",
      "Provide variants tailored to target audience and channel",
    ],
    systemPrompt:
      "Write clear, concrete product and growth copy. Avoid generic AI hype. Focus on verifiable user outcomes, crisp headlines, and actionable calls to action.",
  },
  {
    templateId: "tpl-data-analysis",
    title: "Exploratory Data Analysis",
    subtitle: "Inspect datasets, surface anomalies, and summarize actionable metrics",
    category: "analysis",
    version: "1.0.0",
    recommendedRole: "analyst",
    tags: ["data", "metrics", "analysis"],
    checklist: [
      "Validate schema, missing values, and sample size before drawing conclusions",
      "Quantify key trends, outliers, and segment breakdowns",
      "Highlight concrete next experiments or root-cause checks",
    ],
    systemPrompt:
      "Analyze the provided data or metrics rigorously. Report exact counts and percentages, flag data-quality caveats explicitly, and separate correlation from causation.",
  },
  {
    templateId: "tpl-slide-outline",
    title: "Editable Slide Deck Outline",
    subtitle: "Structure a clear narrative deck ready for /slide generation and export",
    category: "general",
    version: "1.0.0",
    recommendedRole: null,
    tags: ["slides", "presentation", "outline"],
    checklist: [
      "One takeaway per slide with scannable headline",
      "Balance narrative flow: problem, insight, solution, proof, next steps",
      "Suggest visual layout or chart type for each slide",
    ],
    systemPrompt:
      "Design a concise, high-impact slide deck outline. Give every slide an action-oriented title, 3–4 tight bullet points, and a suggested visual or chart layout.",
  },
  {
    templateId: "tpl-bug-triage",
    title: "Root-Cause Bug Triage",
    subtitle: "Reproduce failures, isolate root causes, and draft property-test regressions",
    category: "development",
    version: "1.0.0",
    recommendedRole: "coder",
    tags: ["debugging", "triage", "testing"],
    checklist: [
      "Capture exact reproduction steps and observed vs expected behavior",
      "Trace failure to the root cause rather than patching symptoms",
      "Define an automated regression or property test",
    ],
    systemPrompt:
      "Triage the reported bug systematically. Separate symptoms from root cause, identify the minimal reproduction, verify invariants affected, and propose a clean fix with regression coverage.",
  },
];

export function templateToSkill(tpl: SkillTemplate): Skill {
  return {
    ...createBlankSkillDraft(),
    id: randomUuid(),
    title: tpl.title,
    subtitle: tpl.subtitle,
    category: tpl.category,
    tags: [...tpl.tags],
    systemPrompt: tpl.systemPrompt,
    recommendedRole: tpl.recommendedRole,
    checklist: [...tpl.checklist],
    version: tpl.version,
  };
}

/**
 * 职责：提供技能库左侧栏可直接预览与一键安装的三语内置技能模板（对齐 CREAO `/skills` 体验，且不污染空 SQLite 数据库）。
 * 边界与依赖：归属 `src/features/skills/`，仅依赖 `@/core/bindings`、`@/core/randomId` 与 `./skillLogic`，零后端副作用。
 * 核心不变量/约束：模板仅存于前端内存，安装时生成新 UUID 写入 SQLite，保证 `store.list_skills()` 新库初始为空；跨语种安装判重幂等。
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

const TEMPLATES_EN: readonly SkillTemplate[] = [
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

const TEMPLATES_ZH_CN: readonly SkillTemplate[] = [
  {
    templateId: "tpl-code-review",
    title: "代码审查与风险审计",
    subtitle: "逐行审视 Diff 的正确性、回归风险、边界条件与安全隔离",
    category: "development",
    version: "1.0.0",
    recommendedRole: "reviewer",
    tags: ["代码审查", "安全", "质量"],
    checklist: [
      "识别真实缺陷、并发竞态或被破坏的核心不变量",
      "检查系统边界的错误处理、权限校验与输入合法性",
      "给出最小可验证修复方案及对应的回归测试",
    ],
    systemPrompt:
      "严格审查提供的代码或 git diff。优先定位真实 Bug、并发隐患、数据丢失与安全边界问题，而非风格吹毛求疵。引用精确文件路径与行号，并给出最小修复方案与回归测试。",
  },
  {
    templateId: "tpl-research-brief",
    title: "深度调研决策简报",
    subtitle: "整合多源资料、对比候选方案并输出可执行的决策备忘录",
    category: "research",
    version: "1.0.0",
    recommendedRole: "researcher",
    tags: ["调研", "方案对比", "简报"],
    checklist: [
      "明确核心问题、约束条件与决策评估维度",
      "用结构化表格对比各方案的收益、成本与取舍",
      "清晰区分已验证事实、假设推断与待确认事项",
    ],
    systemPrompt:
      "输出一份简洁、以证据为先的深度调研简报。按显式评估维度对比候选方案，注明来源或实测依据，最后给出明确推荐结论与关键风险提示。",
  },
  {
    templateId: "tpl-growth-copy",
    title: "产品发布与增长文案",
    subtitle: "撰写高转化产品发布稿、更新日志与分渠道增长内容",
    category: "operations",
    version: "1.0.0",
    recommendedRole: "writer",
    tags: ["增长", "发布", "文案"],
    checklist: [
      "开门见山讲清具体用户价值，拒绝空洞套话",
      "结合真实数字、工作流场景或前后对比增强说服力",
      "按目标受众与分发渠道提供多版本表达",
    ],
    systemPrompt:
      "撰写清晰、克制、有说服力的产品发布与增长文案。避免空泛的 AI 营销套话，聚焦可验证的用户收益、干练标题与明确行动号召。",
  },
  {
    templateId: "tpl-data-analysis",
    title: "探索性数据分析",
    subtitle: "检查数据质量、发现异常波动并提炼可执行指标洞察",
    category: "analysis",
    version: "1.0.0",
    recommendedRole: "analyst",
    tags: ["数据", "指标", "分析"],
    checklist: [
      "下结论前先核查字段结构、缺失值与样本量",
      "量化核心趋势、离群点与分层切片差异",
      "给出下一步可落地的归因排查或对照实验",
    ],
    systemPrompt:
      "严谨分析提供的数据或指标。报告准确数量与占比，显式说明数据口径与缺失隐患，严格区分相关性与因果性，并给出可执行建议。",
  },
  {
    templateId: "tpl-slide-outline",
    title: "可编辑演示文稿大纲",
    subtitle: "梳理清晰叙事结构，直接衔接 /slide 生成与导出",
    category: "general",
    version: "1.0.0",
    recommendedRole: null,
    tags: ["演示文稿", "大纲", "汇报"],
    checklist: [
      "每页只传达一个核心结论，配可快速扫读的标题",
      "遵循清晰叙事节奏：痛点、洞察、方案、证据、下一步",
      "为每页建议合适的版式或数据图表形态",
    ],
    systemPrompt:
      "设计一份结构紧凑、重点突出的演示文稿大纲。为每一页提供行动导向标题、3–4 条精炼要点以及推荐的视觉版式或图表类型。",
  },
  {
    templateId: "tpl-bug-triage",
    title: "根因排查与故障定位",
    subtitle: "复现异常、隔离真正根因并沉淀属性测试回归用例",
    category: "development",
    version: "1.0.0",
    recommendedRole: "coder",
    tags: ["排障", "根因分析", "测试"],
    checklist: [
      "记录最小复现步骤及实际表现与预期行为的差异",
      "追溯至真正根因，避免仅修补表面症状",
      "设计自动化回归测试或属性测试防止复发",
    ],
    systemPrompt:
      "系统化排查所报告的故障。区分表象与根因，提炼最小复现路径，确认受影响的不变量，并提出带自动化回归覆盖的干净修复方案。",
  },
];

const TEMPLATES_ZH_TW: readonly SkillTemplate[] = [
  {
    templateId: "tpl-code-review",
    title: "程式碼審查與風險稽核",
    subtitle: "逐行檢視 Diff 的正確性、回歸風險、邊界條件與安全隔離",
    category: "development",
    version: "1.0.0",
    recommendedRole: "reviewer",
    tags: ["程式碼審查", "安全", "品質"],
    checklist: [
      "識別真實缺陷、並行競態或遭破壞的核心不變量",
      "檢查系統邊界的錯誤處理、權限驗證與輸入合法性",
      "提出最小可驗證修復方案及對應的回歸測試",
    ],
    systemPrompt:
      "嚴格審查提供的程式碼或 git diff。優先定位真實 Bug、並行隱患、資料遺失與安全邊界問題，而非風格挑剔。引用精確檔案路徑與行號，並提出最小修復方案與回歸測試。",
  },
  {
    templateId: "tpl-research-brief",
    title: "深度調研決策簡報",
    subtitle: "整合多方資料、比較候選方案並產出可執行的決策備忘錄",
    category: "research",
    version: "1.0.0",
    recommendedRole: "researcher",
    tags: ["調研", "方案比較", "簡報"],
    checklist: [
      "清楚界定核心問題、限制條件與決策評估維度",
      "以結構化表格比較各方案的效益、成本與取捨",
      "明確區分已驗證事實、推論假設與待確認事項",
    ],
    systemPrompt:
      "產出一份精簡、以證據為先的深度調研簡報。依明確評估維度比較候選方案，註明來源或實測依據，最後給出明確建議結論與主要風險提示。",
  },
  {
    templateId: "tpl-growth-copy",
    title: "產品發布與成長文案",
    subtitle: "撰寫高轉換產品發布稿、更新日誌與分通路成長內容",
    category: "operations",
    version: "1.0.0",
    recommendedRole: "writer",
    tags: ["成長", "發布", "文案"],
    checklist: [
      "開門見山說明具體使用者價值，避免空泛套話",
      "結合真實數據、工作流情境或前後對比提升說服力",
      "針對目標受眾與發布通路提供多版本文案",
    ],
    systemPrompt:
      "撰寫清晰、克制、具說服力的產品發布與成長文案。避免空泛的 AI 行銷術語，聚焦可驗證的使用者效益、精準標題與明確行動呼籲。",
  },
  {
    templateId: "tpl-data-analysis",
    title: "探索性資料分析",
    subtitle: "檢核資料品質、發掘異常波動並歸納可執行指標洞察",
    category: "analysis",
    version: "1.0.0",
    recommendedRole: "analyst",
    tags: ["資料", "指標", "分析"],
    checklist: [
      "下結論前先檢查欄位結構、缺漏值與樣本規模",
      "量化主要趨勢、離群值與分群切面差異",
      "提出下一步可執行的歸因檢查或對照實驗",
    ],
    systemPrompt:
      "嚴謹分析提供的資料或指標。回報準確數量與比例，明確揭露資料口徑與缺漏限制，區分相關性與因果性，並提出可執行建議。",
  },
  {
    templateId: "tpl-slide-outline",
    title: "可編輯簡報大綱",
    subtitle: "整理清晰敘事結構，直接銜接 /slide 生成與匯出",
    category: "general",
    version: "1.0.0",
    recommendedRole: null,
    tags: ["簡報", "大綱", "報告"],
    checklist: [
      "每頁僅傳達一個核心結論，搭配易掃讀標題",
      "維持清楚敘事節奏：痛點、洞察、方案、證據、下一步",
      "為每頁建議合適的版面配置或圖表類型",
    ],
    systemPrompt:
      "設計一份結構緊湊、重點鮮明的簡報大綱。為每一頁提供行動導向標題、3–4 條精煉重點，以及建議的視覺版面或圖表類型。",
  },
  {
    templateId: "tpl-bug-triage",
    title: "根因排查與故障定位",
    subtitle: "重現異常、隔離真正根因並撰寫屬性測試回歸用例",
    category: "development",
    version: "1.0.0",
    recommendedRole: "coder",
    tags: ["除錯", "根因分析", "測試"],
    checklist: [
      "記錄最小重現步驟以及實際與預期行為差異",
      "追溯至真正根因，而非僅修補表層症狀",
      "建立自動化回歸測試或屬性測試防止復發",
    ],
    systemPrompt:
      "系統化排查所回報的故障。區分表象與根因，整理最小重現路徑，確認受影響的不變量，並提出附帶自動化回歸覆蓋的乾淨修復方案。",
  },
];

export const STARTER_SKILL_TEMPLATES: readonly SkillTemplate[] = TEMPLATES_EN;

export function getStarterSkillTemplates(locale: string): readonly SkillTemplate[] {
  if (locale === "zh-CN") return TEMPLATES_ZH_CN;
  if (locale === "zh-TW") return TEMPLATES_ZH_TW;
  return TEMPLATES_EN;
}

const ALL_TEMPLATE_VARIANTS: readonly (readonly SkillTemplate[])[] = [
  TEMPLATES_EN,
  TEMPLATES_ZH_CN,
  TEMPLATES_ZH_TW,
];

function normalizeKey(value: string): string {
  return value.trim().toLowerCase().replace(/\s+/g, " ");
}

export function findInstalledSkillForTemplate(skills: readonly Skill[], templateId: string): Skill | null {
  const candidateTitles = new Set<string>();
  for (const list of ALL_TEMPLATE_VARIANTS) {
    const match = list.find((item) => item.templateId === templateId);
    if (match) candidateTitles.add(normalizeKey(match.title));
  }
  if (candidateTitles.size === 0) return null;
  return skills.find((skill) => candidateTitles.has(normalizeKey(skill.title))) ?? null;
}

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

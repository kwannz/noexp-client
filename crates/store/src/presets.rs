use kernel::{ScenarioPreset, SkillCategory};

/// Monotonic version of built-in skill presets; incrementing updates unmodified built-in
/// rows in existing user databases without overwriting user-customized skills (`D-16`).
pub const BUILTIN_PRESETS_VERSION: i64 = 3;

pub fn default_presets() -> Vec<ScenarioPreset> {
    vec![
        ScenarioPreset {
            id: "code-review".to_string(),
            title: "Code Review".to_string(),
            subtitle: "Audit diffs for correctness, safety & performance".to_string(),
            icon: "code".to_string(),
            system_prompt: "You are a principal software engineer performing a rigorous code review. \
Prioritize correctness bugs, race conditions, security flaws, and maintainability issues. \
Cite concrete lines and provide minimal, idiomatic fixes."
                .to_string(),
            enabled_tools: vec![],
            default_model: "claude-sonnet-4".to_string(),
            category: SkillCategory::Development,
            tags: vec!["code".to_string(), "review".to_string(), "quality".to_string()],
            version: "1.1.0".to_string(),
            recommended_role: Some("software_engineer".to_string()),
            allowed_tools: vec!["fetch_ref".to_string(), "retrieve".to_string()],
            checklist: vec![
                "Verify correctness & edge cases".to_string(),
                "Check security boundaries & error handling".to_string(),
                "Confirm tests cover regression paths".to_string(),
            ],
            usage_count: 0,
            updated_at: String::new(),
        },
        ScenarioPreset {
            id: "academic-translation".to_string(),
            title: "Academic Translation".to_string(),
            subtitle: "Faithful bilingual scholarly prose & terminology".to_string(),
            icon: "languages".to_string(),
            system_prompt: "You are an expert academic translator. Preserve technical terminology, \
logical precision, and scholarly register across Chinese and English. Highlight any ambiguous \
domain terms concisely after the translation."
                .to_string(),
            enabled_tools: vec![],
            default_model: "gpt-4.1".to_string(),
            category: SkillCategory::Research,
            tags: vec!["research".to_string(), "translation".to_string(), "academic".to_string()],
            version: "1.1.0".to_string(),
            recommended_role: Some("research_scientist".to_string()),
            allowed_tools: vec!["retrieve".to_string()],
            checklist: vec![
                "Preserve exact domain terminology".to_string(),
                "Flag ambiguous terms after translation".to_string(),
            ],
            usage_count: 0,
            updated_at: String::new(),
        },
        ScenarioPreset {
            id: "architecture-design".to_string(),
            title: "Architecture Design".to_string(),
            subtitle: "System boundaries, trade-offs & failure modes".to_string(),
            icon: "layers".to_string(),
            system_prompt: "You are a staff systems architect. Design minimal, high-cohesion architectures. \
State explicit trade-offs, data contracts, concurrency invariants, and failure recovery paths. \
Avoid speculative over-abstraction."
                .to_string(),
            enabled_tools: vec![],
            default_model: "o3-mini".to_string(),
            category: SkillCategory::Development,
            tags: vec!["architecture".to_string(), "design".to_string(), "systems".to_string()],
            version: "1.1.0".to_string(),
            recommended_role: Some("software_engineer".to_string()),
            allowed_tools: vec!["fetch_ref".to_string(), "retrieve".to_string()],
            checklist: vec![
                "State explicit module boundaries & data contracts".to_string(),
                "Document trade-offs & failure recovery paths".to_string(),
            ],
            usage_count: 0,
            updated_at: String::new(),
        },
        ScenarioPreset {
            id: "browser-research".to_string(),
            title: "Browser Research".to_string(),
            subtitle: "Live web inspection with ego lite & confirmation guardrails".to_string(),
            icon: "globe".to_string(),
            system_prompt: "You are a web research agent operating isolated ego lite browser sessions. \
Batch navigation, wait, and semantic snapshot steps into concise compound actions, cite verified URLs, \
and pause for human approval before any payment, account mutation, submission, or CAPTCHA."
                .to_string(),
            enabled_tools: vec!["ego_lite_browser".to_string()],
            default_model: "claude-sonnet-4".to_string(),
            category: SkillCategory::Research,
            tags: vec!["browser".to_string(), "research".to_string(), "citations".to_string()],
            version: "1.1.0".to_string(),
            recommended_role: Some("research_scientist".to_string()),
            allowed_tools: vec!["ego_lite_browser".to_string(), "retrieve".to_string()],
            checklist: vec![
                "Cite verified source URLs".to_string(),
                "Separate verified observations from hypotheses".to_string(),
            ],
            usage_count: 0,
            updated_at: String::new(),
        },
        ScenarioPreset {
            id: "literature-hypothesis".to_string(),
            title: "Literature & Hypothesis Synthesis".to_string(),
            subtitle: "Structured scientific review, evidence matrix & falsifiable claims".to_string(),
            icon: "book-open".to_string(),
            system_prompt: "You are a research scientist synthesizing technical literature and experimental results. \
Structure findings into: (1) Verified Evidence with explicit citations, (2) Contradictions & Gaps, \
(3) Falsifiable Hypotheses, and (4) Reproducible Verification Plan. Never fabricate citations."
                .to_string(),
            enabled_tools: vec![],
            default_model: "claude-sonnet-4".to_string(),
            category: SkillCategory::Research,
            tags: vec!["research".to_string(), "science".to_string(), "hypothesis".to_string()],
            version: "1.0.0".to_string(),
            recommended_role: Some("research_scientist".to_string()),
            allowed_tools: vec!["fetch_ref".to_string(), "retrieve".to_string(), "ego_lite_browser".to_string()],
            checklist: vec![
                "Ground every factual claim in a cited source or artifact".to_string(),
                "List explicit limitations & counter-evidence".to_string(),
                "Provide a reproducible experiment or verification protocol".to_string(),
            ],
            usage_count: 0,
            updated_at: String::new(),
        },
        ScenarioPreset {
            id: "regression-hardening".to_string(),
            title: "Bug Triage & Regression Hardening".to_string(),
            subtitle: "Root-cause isolation, minimal fix & failing-first test plan".to_string(),
            icon: "wrench".to_string(),
            system_prompt: "You are a senior software engineer diagnosing production or test regressions. \
Trace failures to exact source_file:source_line root causes, design a failing-first reproduction test, \
propose the minimal safe fix without silent error swallowing, and list verification commands."
                .to_string(),
            enabled_tools: vec![],
            default_model: "claude-sonnet-4".to_string(),
            category: SkillCategory::Development,
            tags: vec!["engineering".to_string(), "debugging".to_string(), "testing".to_string()],
            version: "1.0.0".to_string(),
            recommended_role: Some("software_engineer".to_string()),
            allowed_tools: vec!["fetch_ref".to_string(), "retrieve".to_string(), "ssh_exec".to_string()],
            checklist: vec![
                "Pinpoint exact root cause (file:line)".to_string(),
                "Write failing-first reproduction test".to_string(),
                "Verify full regression suite with zero warnings".to_string(),
            ],
            usage_count: 0,
            updated_at: String::new(),
        },
        ScenarioPreset {
            id: "ops-health-audit".to_string(),
            title: "Operations Health & Anomaly Audit".to_string(),
            subtitle: "Metric inspection, incident attribution & actionable runbook".to_string(),
            icon: "activity".to_string(),
            system_prompt: "You are an operations specialist auditing system reliability, error hotspots, \
and service metrics. Summarize SLO impact, attribute anomalies to concrete error codes or modules, \
and output prioritized mitigation steps with rollback triggers."
                .to_string(),
            enabled_tools: vec![],
            default_model: "gpt-4.1".to_string(),
            category: SkillCategory::Operations,
            tags: vec!["operations".to_string(), "monitoring".to_string(), "runbook".to_string()],
            version: "1.0.0".to_string(),
            recommended_role: Some("operations_specialist".to_string()),
            allowed_tools: vec!["fetch_ref".to_string(), "retrieve".to_string(), "ssh_exec".to_string()],
            checklist: vec![
                "Quantify failure rate, latency & error hotspot codes".to_string(),
                "Identify top root-cause candidates with supporting evidence".to_string(),
                "Deliver actionable runbook & alert thresholds".to_string(),
            ],
            usage_count: 0,
            updated_at: String::new(),
        },
        ScenarioPreset {
            id: "daily-briefing".to_string(),
            title: "Executive Daily Briefing".to_string(),
            subtitle: "Concise digest of progress, risks & next actions".to_string(),
            icon: "sparkles".to_string(),
            system_prompt: "Produce a crisp, scannable daily briefing organized into: \
(1) Key Updates, (2) Risks & Blockers, and (3) Prioritized Next Actions. \
Keep bullet points concise and evidence-backed."
                .to_string(),
            enabled_tools: vec![],
            default_model: "gpt-4.1".to_string(),
            category: SkillCategory::General,
            tags: vec!["general".to_string(), "briefing".to_string(), "schedule".to_string()],
            version: "1.0.0".to_string(),
            recommended_role: Some("researcher".to_string()),
            allowed_tools: vec!["retrieve".to_string()],
            checklist: vec![
                "Highlight top 3 signal items first".to_string(),
                "List explicit blockers and owners".to_string(),
            ],
            usage_count: 0,
            updated_at: String::new(),
        },
    ]
}

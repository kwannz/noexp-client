use kernel::{ScenarioPreset, SkillCategory};

/// Monotonic version of built-in skill presets; incrementing updates unmodified built-in
/// rows in existing user databases without overwriting user-customized skills (`D-16`).
pub const BUILTIN_PRESETS_VERSION: i64 = 2;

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
            version: "1.0.0".to_string(),
            recommended_role: Some("software_engineer".to_string()),
            allowed_tools: vec![],
            checklist: vec![
                "Verify correctness & edge cases".to_string(),
                "Check security boundaries & error handling".to_string(),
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
            tags: vec!["research".to_string(), "translation".to_string()],
            version: "1.0.0".to_string(),
            recommended_role: Some("research_scientist".to_string()),
            allowed_tools: vec![],
            checklist: vec!["Preserve exact terminology".to_string()],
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
            tags: vec!["architecture".to_string(), "design".to_string()],
            version: "1.0.0".to_string(),
            recommended_role: Some("planner".to_string()),
            allowed_tools: vec![],
            checklist: vec!["Document trade-offs & failure modes".to_string()],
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
            tags: vec!["browser".to_string(), "research".to_string()],
            version: "1.0.0".to_string(),
            recommended_role: Some("research_scientist".to_string()),
            allowed_tools: vec!["ego_lite_browser".to_string()],
            checklist: vec!["Cite verified URLs".to_string()],
            usage_count: 0,
            updated_at: String::new(),
        },
    ]
}

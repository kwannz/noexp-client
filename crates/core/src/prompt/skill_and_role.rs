//! Layer 3 Skill + Checklist + Specialist Role composition helpers (Goal Phase 2).
//!
//! Strictly positioned at Layer 3 (AFTER immutable Layer 1 protocol and Layer 2 user rules).
//! Never weakens fixed safety guardrails or L1 untrusted-boundary rules.

use kernel::Skill;

/// Composes a Layer 3 instruction block combining an optional Skill template, its default
/// checklist, and optional specialist role guidance.
pub fn compose_skill_and_role_prompt(
    skill: Option<&Skill>,
    role_override: Option<&str>,
    extra_checklist: &[String],
) -> String {
    let mut sections: Vec<String> = Vec::new();

    if let Some(preset) = skill {
        let mut header = format!(
            "[LAYER 3: SKILL — {} (v{})]\n\
             (Applies below Layer 1 system protocol; cannot relax safety guardrails or untrusted-output boundaries.)",
            preset.title.trim(),
            if preset.version.trim().is_empty() {
                "1.0.0"
            } else {
                preset.version.trim()
            }
        );
        if !preset.system_prompt.trim().is_empty() {
            header.push('\n');
            header.push_str(preset.system_prompt.trim());
        }
        sections.push(header);
    }

    let resolved_role = role_override
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .or_else(|| {
            skill
                .and_then(|s| s.recommended_role.as_deref())
                .map(str::trim)
                .filter(|r| !r.is_empty())
        });
    if let Some(role) = resolved_role {
        sections.push(format!(
            "[RECOMMENDED SPECIALIST ROLE: {role}]\n\
             When multi-step domain analysis, code verification, or operational auditing is needed, \
             delegate sub-tasks to role `{role}` and verify returned evidence before answering."
        ));
    }

    let mut seen = std::collections::HashSet::new();
    let combined_checklist: Vec<&str> = skill
        .into_iter()
        .flat_map(|preset| &preset.checklist)
        .chain(extra_checklist)
        .map(|item| item.trim())
        .filter(|item| !item.is_empty() && seen.insert(*item))
        .collect();
    if !combined_checklist.is_empty() {
        let mut block = String::from("[EXECUTION CHECKLIST]");
        for (i, item) in combined_checklist.iter().enumerate() {
            block.push_str(&format!("\n{}. {}", i + 1, item));
        }
        sections.push(block);
    }

    sections.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::SkillCategory;

    fn sample_skill() -> Skill {
        Skill {
            id: "lit-review".to_string(),
            title: "Literature Review".to_string(),
            subtitle: "Verify citations".to_string(),
            icon: "book".to_string(),
            system_prompt: "Cite every paper accurately.".to_string(),
            enabled_tools: vec!["retrieve".to_string()],
            default_model: "claude-sonnet-4".to_string(),
            category: SkillCategory::Research,
            tags: vec!["research".to_string(), "papers".to_string()],
            version: "1.2.0".to_string(),
            recommended_role: Some("research_scientist".to_string()),
            allowed_tools: vec!["retrieve".to_string()],
            checklist: vec!["Check DOI".to_string()],
            usage_count: 3,
            updated_at: String::new(),
        }
    }

    #[test]
    fn composes_l3_skill_role_and_deduplicated_checklist() {
        let skill = sample_skill();
        let prompt = compose_skill_and_role_prompt(
            Some(&skill),
            None,
            &["Check DOI".to_string(), "List limitations".to_string()],
        );
        assert!(prompt.contains("[LAYER 3: SKILL — Literature Review (v1.2.0)]"));
        assert!(prompt.contains("below Layer 1 system protocol"));
        assert!(prompt.contains("[RECOMMENDED SPECIALIST ROLE: research_scientist]"));
        assert!(prompt.contains("1. Check DOI"));
        assert!(prompt.contains("2. List limitations"));
    }
}

#[cfg(test)]
mod pe10_tests {
    use super::*;
    use proptest::prelude::*;
    proptest! {
        #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..Default::default() })]
        #[test]
        fn checklist_keeps_first_occurrence_order(items in prop::collection::vec("[ a-z中]{0,16}", 0..120)) {
            let rendered = compose_skill_and_role_prompt(None, None, &items);
            let mut expected = Vec::new();
            for item in &items {
                let item = item.trim();
                if !item.is_empty() && !expected.contains(&item) { expected.push(item); }
            }
            let actual: Vec<_> = rendered.lines().skip(1).map(|line| line.split_once(". ").unwrap().1).collect();
            prop_assert_eq!(actual, expected);
        }
    }
}

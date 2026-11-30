//! Layer 3 Skill + Checklist + Specialist Role composition helpers (Goal Phase 2).
//!
//! Strictly positioned at Layer 3 (AFTER immutable Layer 1 protocol and Layer 2 user rules).
//! Never weakens fixed safety guardrails or L1 untrusted-boundary rules.

use kernel::{ScenarioPreset, SkillCategory};

/// Composes a Layer 3 instruction block combining an optional Skill template, its default
/// checklist, and optional specialist role guidance.
pub fn compose_skill_and_role_prompt(
    skill: Option<&ScenarioPreset>,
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

    let mut combined_checklist: Vec<&str> = Vec::new();
    if let Some(preset) = skill {
        for item in &preset.checklist {
            let clean = item.trim();
            if !clean.is_empty() && !combined_checklist.contains(&clean) {
                combined_checklist.push(clean);
            }
        }
    }
    for item in extra_checklist {
        let clean = item.trim();
        if !clean.is_empty() && !combined_checklist.contains(&clean) {
            combined_checklist.push(clean);
        }
    }
    if !combined_checklist.is_empty() {
        let mut block = String::from("[EXECUTION CHECKLIST]");
        for (i, item) in combined_checklist.iter().enumerate() {
            block.push_str(&format!("\n{}. {}", i + 1, item));
        }
        sections.push(block);
    }

    sections.join("\n\n")
}

/// Filters a skill catalog by optional category, tag (case-insensitive), and keyword query.
pub fn filter_skills<'a>(
    skills: &'a [ScenarioPreset],
    category: Option<SkillCategory>,
    tag: Option<&str>,
    query: Option<&str>,
) -> Vec<&'a ScenarioPreset> {
    let tag_norm = tag.map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty());
    let q_norm = query
        .map(|q| q.trim().to_lowercase())
        .filter(|q| !q.is_empty());

    skills
        .iter()
        .filter(|s| {
            if let Some(cat) = category {
                if s.category != cat {
                    return false;
                }
            }
            if let Some(ref tn) = tag_norm {
                if !s.tags.iter().any(|t| t.eq_ignore_ascii_case(tn)) {
                    return false;
                }
            }
            if let Some(ref qn) = q_norm {
                let hay = format!(
                    "{} {} {} {}",
                    s.title.to_lowercase(),
                    s.subtitle.to_lowercase(),
                    s.tags.join(" ").to_lowercase(),
                    s.recommended_role
                        .as_deref()
                        .unwrap_or("")
                        .to_lowercase()
                );
                if !hay.contains(qn) {
                    return false;
                }
            }
            true
        })
        .collect()
}

/// Renders a Skill Library slice into portable Markdown documentation for export.
pub fn export_skills_as_markdown(skills: &[ScenarioPreset]) -> String {
    let mut out = String::from("# noexp Skill Library Export\n");
    for s in skills {
        out.push_str(&format!(
            "\n## {} (`{}` · v{})\n",
            s.title,
            s.id,
            if s.version.is_empty() { "1.0.0" } else { &s.version }
        ));
        if !s.subtitle.is_empty() {
            out.push_str(&format!("{}\n", s.subtitle));
        }
        if !s.tags.is_empty() {
            out.push_str(&format!("- **Tags**: {}\n", s.tags.join(", ")));
        }
        if let Some(ref role) = s.recommended_role {
            out.push_str(&format!("- **Recommended Role**: `{role}`\n"));
        }
        if !s.checklist.is_empty() {
            out.push_str("- **Checklist**:\n");
            for item in &s.checklist {
                out.push_str(&format!("  - [ ] {item}\n"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_skill() -> ScenarioPreset {
        ScenarioPreset {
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

    #[test]
    fn filters_skills_by_category_tag_and_query_and_exports_markdown() {
        let skills = vec![sample_skill()];
        assert_eq!(
            filter_skills(&skills, Some(SkillCategory::Research), Some("PAPERS"), Some("citation")).len(),
            1
        );
        assert!(filter_skills(&skills, Some(SkillCategory::Operations), None, None).is_empty());
        let md = export_skills_as_markdown(&skills);
        assert!(md.contains("## Literature Review (`lit-review` · v1.2.0)"));
        assert!(md.contains("- [ ] Check DOI"));
    }
}

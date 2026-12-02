//! Specialist Agent Roles for Research Science (科研), Software Engineering (开发),
//! and Operations (运营) (Goal Phase 2A / Section 6.3 extension, Layer 1).
//!
//! Strictly obeys Rule 3 (`CORE_LAYER_ORDER = 1`): imports only sibling `delegate::RoleLimits`
//! and never references `crate::run`, `crate::orchestrate`, or `crate::prompt`.

use super::delegate::RoleLimits;
use super::registry::{
    EGO_BROWSER_RUN_TOOL_NAME, FETCH_REF_TOOL_NAME, RETRIEVE_TOOL_NAME, SSH_EXEC_TOOL_NAME,
    WORKSPACE_EDIT_TOOL_NAME, WORKSPACE_GLOB_TOOL_NAME, WORKSPACE_GREP_TOOL_NAME,
    WORKSPACE_READ_TOOL_NAME, WORKSPACE_TERMINAL_TOOL_NAME, WORKSPACE_WRITE_TOOL_NAME,
};

pub const RESEARCH_SCIENTIST_ROLE_TEMPLATE: &str =
    include_str!("../prompt/templates/roles/research_scientist_v2.md");
pub const SOFTWARE_ENGINEER_ROLE_TEMPLATE: &str =
    include_str!("../prompt/templates/roles/software_engineer_v2.md");
pub const OPERATIONS_SPECIALIST_ROLE_TEMPLATE: &str =
    include_str!("../prompt/templates/roles/operations_specialist_v2.md");

/// Read-only research toolset: browser snapshots + stored refs + memory recall + read-only workspace tools.
/// Excludes `ssh_exec`, `remember`, `delegate`, `request_capability`, write/edit, and terminal exec.
pub const RESEARCH_SCIENTIST_ALLOWED_TOOLS: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    FETCH_REF_TOOL_NAME,
    RETRIEVE_TOOL_NAME,
    WORKSPACE_READ_TOOL_NAME,
    WORKSPACE_GLOB_TOOL_NAME,
    WORKSPACE_GREP_TOOL_NAME,
];

/// Software engineering toolset: browser + SSH + stored refs + memory recall + full workspace tools.
/// Strictly excludes `remember`, recursive `delegate`, and `request_capability`.
pub const SOFTWARE_ENGINEER_ALLOWED_TOOLS: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    SSH_EXEC_TOOL_NAME,
    FETCH_REF_TOOL_NAME,
    RETRIEVE_TOOL_NAME,
    WORKSPACE_READ_TOOL_NAME,
    WORKSPACE_GLOB_TOOL_NAME,
    WORKSPACE_GREP_TOOL_NAME,
    WORKSPACE_EDIT_TOOL_NAME,
    WORKSPACE_WRITE_TOOL_NAME,
    WORKSPACE_TERMINAL_TOOL_NAME,
];

/// Operations toolset: browser + SSH + stored refs + memory recall + read-only workspace & terminal tools.
/// Strictly excludes `remember`, `workspace_edit_file`, `workspace_write_file`, recursive `delegate`, and `request_capability`.
pub const OPERATIONS_SPECIALIST_ALLOWED_TOOLS: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    SSH_EXEC_TOOL_NAME,
    FETCH_REF_TOOL_NAME,
    RETRIEVE_TOOL_NAME,
    WORKSPACE_READ_TOOL_NAME,
    WORKSPACE_GLOB_TOOL_NAME,
    WORKSPACE_GREP_TOOL_NAME,
    WORKSPACE_TERMINAL_TOOL_NAME,
];

pub const RESEARCH_SCIENTIST_LIMITS: RoleLimits = RoleLimits {
    max_tool_steps: 10,
    max_duration_secs: 120,
};

pub const SOFTWARE_ENGINEER_LIMITS: RoleLimits = RoleLimits {
    max_tool_steps: 14,
    max_duration_secs: 180,
};

pub const OPERATIONS_SPECIALIST_LIMITS: RoleLimits = RoleLimits {
    max_tool_steps: 12,
    max_duration_secs: 150,
};

/// Domain-specific metadata and default verification criteria for a specialist built-in role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpecialistRoleProfile {
    pub id: &'static str,
    pub domain: &'static str,
    pub display_name: &'static str,
    pub template: &'static str,
    pub allowed_tools: &'static [&'static str],
    pub default_limits: RoleLimits,
    pub default_acceptance_criteria: &'static str,
}

pub const RESEARCH_SCIENTIST_PROFILE: SpecialistRoleProfile = SpecialistRoleProfile {
    id: "research_scientist",
    domain: "research",
    display_name: "Research Scientist",
    template: RESEARCH_SCIENTIST_ROLE_TEMPLATE,
    allowed_tools: RESEARCH_SCIENTIST_ALLOWED_TOOLS,
    default_limits: RESEARCH_SCIENTIST_LIMITS,
    default_acceptance_criteria: "All claims cite primary sources or stored reference IDs (ref_*/artifact_*), separate verified evidence from hypotheses, and state reproducibility assumptions.",
};

pub const SOFTWARE_ENGINEER_PROFILE: SpecialistRoleProfile = SpecialistRoleProfile {
    id: "software_engineer",
    domain: "engineering",
    display_name: "Software Engineer",
    template: SOFTWARE_ENGINEER_ROLE_TEMPLATE,
    allowed_tools: SOFTWARE_ENGINEER_ALLOWED_TOOLS,
    default_limits: SOFTWARE_ENGINEER_LIMITS,
    default_acceptance_criteria: "Minimal surgical changes verified by concrete command/test evidence (ref_*/artifact_*) with zero regressions or swallowed errors.",
};

pub const OPERATIONS_SPECIALIST_PROFILE: SpecialistRoleProfile = SpecialistRoleProfile {
    id: "operations_specialist",
    domain: "operations",
    display_name: "Operations Specialist",
    template: OPERATIONS_SPECIALIST_ROLE_TEMPLATE,
    allowed_tools: OPERATIONS_SPECIALIST_ALLOWED_TOOLS,
    default_limits: OPERATIONS_SPECIALIST_LIMITS,
    default_acceptance_criteria: "Quantified baseline vs observed metrics, confirmed root cause vs hypotheses, prioritized actions, and concrete evidence reference IDs (ref_*/artifact_*).",
};

pub const SPECIALIST_ROLE_PROFILES: [SpecialistRoleProfile; 3] = [
    RESEARCH_SCIENTIST_PROFILE,
    SOFTWARE_ENGINEER_PROFILE,
    OPERATIONS_SPECIALIST_PROFILE,
];

#[cfg(test)]
mod tests {
    use crate::tools::delegate::BuiltInRole;
    use crate::tools::registry::DELEGATE_TOOL_NAME;

    fn fnv1a_64(bytes: &[u8]) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    /// Single-character-sensitive snapshot test for all 3 specialist versioned role templates (M8 v2).
    #[test]
    fn goal_p2_specialist_role_templates_exact_byte_snapshots() {
        let expected: [(BuiltInRole, usize, u64); 3] = [
            (BuiltInRole::ResearchScientist, 1010, 0xbdde_bbeb_2d09_f325),
            (BuiltInRole::SoftwareEngineer, 1137, 0xfe6b_07f5_4ab1_594a),
            (
                BuiltInRole::OperationsSpecialist,
                1008,
                0x2994_dfff_da96_3dd5,
            ),
        ];

        for (role, expected_len, expected_hash) in expected {
            let tpl = role.prompt_template();
            assert_eq!(
                tpl.len(),
                expected_len,
                "{}_v2.md byte length changed; bump version & review intentionally",
                role.as_str()
            );
            assert_eq!(
                fnv1a_64(tpl.as_bytes()),
                expected_hash,
                "{}_v2.md FNV-1a hash changed; any 1-char edit must be explicitly reviewed",
                role.as_str()
            );
            assert!(tpl.starts_with("[LAYER 3: ROLE — "));
            assert!(tpl.contains(" v2]"));
            assert!(
                !role.allows_tool(DELEGATE_TOOL_NAME),
                "specialist role {:?} must not allow recursive delegate",
                role
            );
            assert!(
                !role.allows_tool("request_capability"),
                "specialist role {:?} must not allow request_capability",
                role
            );
            assert!(role.default_acceptance_criteria().is_some());
        }
    }

    #[test]
    fn goal_p2_specialist_role_aliases_and_domain_profiles() {
        assert_eq!(
            BuiltInRole::from_str_name("research_scientist"),
            Some(BuiltInRole::ResearchScientist)
        );
        assert_eq!(
            BuiltInRole::from_str_name("科研"),
            Some(BuiltInRole::ResearchScientist)
        );
        assert_eq!(
            BuiltInRole::from_str_name("software_engineer"),
            Some(BuiltInRole::SoftwareEngineer)
        );
        assert_eq!(
            BuiltInRole::from_str_name("开发"),
            Some(BuiltInRole::SoftwareEngineer)
        );
        assert_eq!(
            BuiltInRole::from_str_name("operations_specialist"),
            Some(BuiltInRole::OperationsSpecialist)
        );
        assert_eq!(
            BuiltInRole::from_str_name("运营"),
            Some(BuiltInRole::OperationsSpecialist)
        );

        // Serde deserialization accepts both canonical snake_case and Chinese aliases.
        let zh_req: crate::tools::delegate::DelegateRequest =
            serde_json::from_str(r#"{"task":"Inspect latency","role":"运营"}"#)
                .expect("deserialize Chinese alias");
        assert_eq!(zh_req.role, BuiltInRole::OperationsSpecialist);

        // ResearchScientist is strictly read-only (no ssh_exec, no remember).
        assert!(!BuiltInRole::ResearchScientist.allows_tool("ssh_exec"));
        assert!(!BuiltInRole::ResearchScientist.allows_tool("remember"));
        assert!(BuiltInRole::ResearchScientist.allows_tool("ego_browser_run"));
        assert!(BuiltInRole::SoftwareEngineer.allows_tool("ssh_exec"));
        assert!(BuiltInRole::OperationsSpecialist.allows_tool("ssh_exec"));
    }
}

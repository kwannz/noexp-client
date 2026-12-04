//! 职责：定义科研（`research_scientist`）、开发（`software_engineer`）与运营（`operations_specialist`）三大领域专家角色档案与模板校验。
//! 边界与依赖：位于 `crates/core/src/tools`（Layer 1），仅引用同目录 `delegate::RoleLimits` 与 `registry`。
//! 核心不变量/约束：模板正文在编译期通过 FNV-1a 快照锁定；专家角色严禁递归调用 `delegate` 或写长期记忆 `remember`。

use super::delegate::RoleLimits;
use super::registry::{EGO_BROWSER_RUN_TOOL_NAME, SSH_EXEC_TOOL_NAME};

pub const RESEARCH_SCIENTIST_ROLE_TEMPLATE: &str =
    include_str!("../prompt/templates/roles/research_scientist_v2.md");
pub const SOFTWARE_ENGINEER_ROLE_TEMPLATE: &str =
    include_str!("../prompt/templates/roles/software_engineer_v2.md");
pub const OPERATIONS_SPECIALIST_ROLE_TEMPLATE: &str =
    include_str!("../prompt/templates/roles/operations_specialist_v2.md");

pub const RESEARCH_SCIENTIST_ALLOWED_TOOLS: &[&str] = &[EGO_BROWSER_RUN_TOOL_NAME, "read"];
pub const SOFTWARE_ENGINEER_ALLOWED_TOOLS: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    SSH_EXEC_TOOL_NAME,
    "read",
    "write",
    "edit",
    "bash",
];
pub const OPERATIONS_SPECIALIST_ALLOWED_TOOLS: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    SSH_EXEC_TOOL_NAME,
    "read",
    "bash",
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
            assert_eq!(tpl.len(), expected_len);
            assert_eq!(fnv1a_64(tpl.as_bytes()), expected_hash);
            assert!(tpl.starts_with("[LAYER 3: ROLE — "));
            assert!(!role.allowed_tools().contains(&DELEGATE_TOOL_NAME));
            assert!(!role.allowed_tools().contains(&"remember"));
        }
    }
}

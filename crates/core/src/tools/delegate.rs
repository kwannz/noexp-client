//! 职责：单表驱动定义 8 个内置子代理角色（`BuiltInRole`）、执行预算上限（`RoleLimits`）与编译期锁定的 Layer 3 角色模板。
//! 边界与依赖：位于 `crates/core/src/tools`（Layer 1），仅依赖 `kernel` 与同目录 `registry`。
//! 核心不变量/约束：任何内置子代理角色的工具白名单均严禁包含 `delegate` 或 `remember`，防止无限递归扇出与未授权持久记忆污染。

use serde::{Deserialize, Serialize};

use crate::tools::registry::{EGO_BROWSER_RUN_TOOL_NAME, SSH_EXEC_TOOL_NAME};

pub const ROLE_TEMPLATE_VERSION: &str = "v2";
pub const MIN_DELEGATE_TOOL_STEPS: u32 = 1;
pub const MAX_DELEGATE_TOOL_STEPS: u32 = 32;
pub const MIN_DELEGATE_DURATION_SECS: u64 = 5;
pub const MAX_DELEGATE_DURATION_SECS: u64 = 600;

const TOOLS_READ: &[&str] = &[EGO_BROWSER_RUN_TOOL_NAME, "read"];
const TOOLS_VERIFY: &[&str] = &[EGO_BROWSER_RUN_TOOL_NAME, SSH_EXEC_TOOL_NAME, "read"];
const TOOLS_OPS: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    SSH_EXEC_TOOL_NAME,
    "read",
    "bash",
];
const TOOLS_BUILD: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    SSH_EXEC_TOOL_NAME,
    "read",
    "write",
    "edit",
    "bash",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RoleLimits {
    pub max_tool_steps: u32,
    pub max_duration_secs: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuiltInRole {
    #[serde(alias = "调研")]
    Researcher,
    #[serde(alias = "操作")]
    Operator,
    #[serde(alias = "构建")]
    Builder,
    #[serde(alias = "验收")]
    Verifier,
    #[serde(alias = "通用")]
    General,
    #[serde(alias = "科研", alias = "research")]
    ResearchScientist,
    #[serde(alias = "开发", alias = "engineering", alias = "engineer")]
    SoftwareEngineer,
    #[serde(alias = "运营", alias = "operations", alias = "ops")]
    OperationsSpecialist,
}

struct BuiltinRoleMeta {
    role: BuiltInRole,
    id: &'static str,
    display_name: &'static str,
    aliases: &'static [&'static str],
    template: &'static str,
    tools: &'static [&'static str],
    limits: RoleLimits,
}

const ROLE_TABLE: [BuiltinRoleMeta; 8] = [
    BuiltinRoleMeta {
        role: BuiltInRole::Researcher,
        id: "researcher",
        display_name: "Researcher",
        aliases: &["researcher", "调研"],
        template: include_str!("../prompt/templates/roles/researcher_v2.md"),
        tools: TOOLS_READ,
        limits: RoleLimits {
            max_tool_steps: 8,
            max_duration_secs: 90,
        },
    },
    BuiltinRoleMeta {
        role: BuiltInRole::Operator,
        id: "operator",
        display_name: "Operator",
        aliases: &["operator", "操作"],
        template: include_str!("../prompt/templates/roles/operator_v2.md"),
        tools: TOOLS_OPS,
        limits: RoleLimits {
            max_tool_steps: 10,
            max_duration_secs: 120,
        },
    },
    BuiltinRoleMeta {
        role: BuiltInRole::Builder,
        id: "builder",
        display_name: "Builder",
        aliases: &["builder", "构建"],
        template: include_str!("../prompt/templates/roles/builder_v2.md"),
        tools: TOOLS_BUILD,
        limits: RoleLimits {
            max_tool_steps: 12,
            max_duration_secs: 150,
        },
    },
    BuiltinRoleMeta {
        role: BuiltInRole::Verifier,
        id: "verifier",
        display_name: "Verifier",
        aliases: &["verifier", "验收"],
        template: include_str!("../prompt/templates/roles/verifier_v2.md"),
        tools: TOOLS_VERIFY,
        limits: RoleLimits {
            max_tool_steps: 6,
            max_duration_secs: 60,
        },
    },
    BuiltinRoleMeta {
        role: BuiltInRole::General,
        id: "general",
        display_name: "General",
        aliases: &["general", "通用"],
        template: include_str!("../prompt/templates/roles/general_v2.md"),
        tools: TOOLS_BUILD,
        limits: RoleLimits {
            max_tool_steps: 10,
            max_duration_secs: 120,
        },
    },
    BuiltinRoleMeta {
        role: BuiltInRole::ResearchScientist,
        id: "research_scientist",
        display_name: "Research Scientist",
        aliases: &["research_scientist", "research", "科研"],
        template: include_str!("../prompt/templates/roles/research_scientist_v2.md"),
        tools: TOOLS_READ,
        limits: RoleLimits {
            max_tool_steps: 10,
            max_duration_secs: 120,
        },
    },
    BuiltinRoleMeta {
        role: BuiltInRole::SoftwareEngineer,
        id: "software_engineer",
        display_name: "Software Engineer",
        aliases: &["software_engineer", "engineering", "engineer", "开发"],
        template: include_str!("../prompt/templates/roles/software_engineer_v2.md"),
        tools: TOOLS_BUILD,
        limits: RoleLimits {
            max_tool_steps: 14,
            max_duration_secs: 180,
        },
    },
    BuiltinRoleMeta {
        role: BuiltInRole::OperationsSpecialist,
        id: "operations_specialist",
        display_name: "Operations Specialist",
        aliases: &["operations_specialist", "operations", "ops", "运营"],
        template: include_str!("../prompt/templates/roles/operations_specialist_v2.md"),
        tools: TOOLS_OPS,
        limits: RoleLimits {
            max_tool_steps: 12,
            max_duration_secs: 150,
        },
    },
];

impl BuiltInRole {
    pub const ALL: [BuiltInRole; 8] = [
        BuiltInRole::Researcher,
        BuiltInRole::Operator,
        BuiltInRole::Builder,
        BuiltInRole::Verifier,
        BuiltInRole::General,
        BuiltInRole::ResearchScientist,
        BuiltInRole::SoftwareEngineer,
        BuiltInRole::OperationsSpecialist,
    ];

    fn meta(self) -> &'static BuiltinRoleMeta {
        &ROLE_TABLE[self as usize]
    }

    pub fn as_str(&self) -> &'static str {
        self.meta().id
    }

    pub fn display_name(&self) -> &'static str {
        self.meta().display_name
    }

    pub fn from_str_name(value: &str) -> Option<Self> {
        let needle = value.trim().to_ascii_lowercase();
        ROLE_TABLE
            .iter()
            .find(|m| m.aliases.contains(&needle.as_str()))
            .map(|m| m.role)
    }

    pub fn template_version(&self) -> &'static str {
        ROLE_TEMPLATE_VERSION
    }

    pub fn prompt_template(&self) -> &'static str {
        self.meta().template
    }

    pub fn allowed_tools(&self) -> &'static [&'static str] {
        self.meta().tools
    }

    pub fn default_limits(&self) -> RoleLimits {
        self.meta().limits
    }
}

#[cfg(test)]
mod tests {
    use super::BuiltInRole;
    use crate::tools::registry::{DELEGATE_TOOL_NAME, REMEMBER_TOOL_NAME};

    fn fnv1a_64(bytes: &[u8]) -> u64 {
        bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        })
    }

    #[test]
    fn goal_p2_specialist_role_templates_exact_byte_snapshots() {
        for (role, expected_len, expected_hash) in [
            (BuiltInRole::ResearchScientist, 1010, 0xbdde_bbeb_2d09_f325),
            (BuiltInRole::SoftwareEngineer, 1137, 0xfe6b_07f5_4ab1_594a),
            (
                BuiltInRole::OperationsSpecialist,
                1008,
                0x2994_dfff_da96_3dd5,
            ),
        ] {
            let tpl = role.prompt_template();
            assert_eq!(tpl.len(), expected_len);
            assert_eq!(fnv1a_64(tpl.as_bytes()), expected_hash);
            assert!(tpl.starts_with("[LAYER 3: ROLE — "));
            assert!(!role.allowed_tools().contains(&DELEGATE_TOOL_NAME));
            assert!(!role.allowed_tools().contains(&REMEMBER_TOOL_NAME));
        }
    }
}

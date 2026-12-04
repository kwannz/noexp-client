//! 职责：定义 8 个内置只读子代理角色（`BuiltInRole`）、执行预算上限（`RoleLimits`）与编译期锁定的 Layer 3 角色模板。
//! 边界与依赖：位于 `crates/core/src/tools`（Layer 1），仅依赖 `kernel`、同目录 `registry` 与 `specialist_roles`。
//! 核心不变量/约束：任何内置子代理角色的工具白名单均严禁包含 `delegate` 或 `remember`，防止无限递归扇出与未授权持久记忆污染。

use serde::{Deserialize, Serialize};

use super::specialist_roles::{
    OPERATIONS_SPECIALIST_PROFILE, RESEARCH_SCIENTIST_PROFILE, SOFTWARE_ENGINEER_PROFILE,
};
use crate::tools::registry::{EGO_BROWSER_RUN_TOOL_NAME, SSH_EXEC_TOOL_NAME};

pub const ROLE_TEMPLATE_VERSION: &str = "v2";
pub const MIN_DELEGATE_TOOL_STEPS: u32 = 1;
pub const MAX_DELEGATE_TOOL_STEPS: u32 = 32;
pub const MIN_DELEGATE_DURATION_SECS: u64 = 5;
pub const MAX_DELEGATE_DURATION_SECS: u64 = 600;

pub const RESEARCHER_ROLE_TEMPLATE: &str =
    include_str!("../prompt/templates/roles/researcher_v2.md");
pub const OPERATOR_ROLE_TEMPLATE: &str = include_str!("../prompt/templates/roles/operator_v2.md");
pub const BUILDER_ROLE_TEMPLATE: &str = include_str!("../prompt/templates/roles/builder_v2.md");
pub const VERIFIER_ROLE_TEMPLATE: &str = include_str!("../prompt/templates/roles/verifier_v2.md");
pub const GENERAL_ROLE_TEMPLATE: &str = include_str!("../prompt/templates/roles/general_v2.md");

const RESEARCHER_ALLOWED_TOOLS: &[&str] = &[EGO_BROWSER_RUN_TOOL_NAME, "read"];
const OPERATOR_ALLOWED_TOOLS: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    SSH_EXEC_TOOL_NAME,
    "read",
    "bash",
];
const BUILDER_ALLOWED_TOOLS: &[&str] = &[
    EGO_BROWSER_RUN_TOOL_NAME,
    SSH_EXEC_TOOL_NAME,
    "read",
    "write",
    "edit",
    "bash",
];
const VERIFIER_ALLOWED_TOOLS: &[&str] = &[EGO_BROWSER_RUN_TOOL_NAME, SSH_EXEC_TOOL_NAME, "read"];
const GENERAL_ALLOWED_TOOLS: &[&str] = &[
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

    pub fn as_str(&self) -> &'static str {
        match self {
            BuiltInRole::Researcher => "researcher",
            BuiltInRole::Operator => "operator",
            BuiltInRole::Builder => "builder",
            BuiltInRole::Verifier => "verifier",
            BuiltInRole::General => "general",
            BuiltInRole::ResearchScientist => RESEARCH_SCIENTIST_PROFILE.id,
            BuiltInRole::SoftwareEngineer => SOFTWARE_ENGINEER_PROFILE.id,
            BuiltInRole::OperationsSpecialist => OPERATIONS_SPECIALIST_PROFILE.id,
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            BuiltInRole::Researcher => "Researcher",
            BuiltInRole::Operator => "Operator",
            BuiltInRole::Builder => "Builder",
            BuiltInRole::Verifier => "Verifier",
            BuiltInRole::General => "General",
            BuiltInRole::ResearchScientist => RESEARCH_SCIENTIST_PROFILE.display_name,
            BuiltInRole::SoftwareEngineer => SOFTWARE_ENGINEER_PROFILE.display_name,
            BuiltInRole::OperationsSpecialist => OPERATIONS_SPECIALIST_PROFILE.display_name,
        }
    }

    pub fn from_str_name(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "researcher" | "调研" => Some(BuiltInRole::Researcher),
            "operator" | "操作" => Some(BuiltInRole::Operator),
            "builder" | "构建" => Some(BuiltInRole::Builder),
            "verifier" | "验收" => Some(BuiltInRole::Verifier),
            "general" | "通用" => Some(BuiltInRole::General),
            "research_scientist" | "research" | "科研" => Some(BuiltInRole::ResearchScientist),
            "software_engineer" | "engineering" | "engineer" | "开发" => {
                Some(BuiltInRole::SoftwareEngineer)
            }
            "operations_specialist" | "operations" | "ops" | "运营" => {
                Some(BuiltInRole::OperationsSpecialist)
            }
            _ => None,
        }
    }

    pub fn template_version(&self) -> &'static str {
        ROLE_TEMPLATE_VERSION
    }

    pub fn prompt_template(&self) -> &'static str {
        match self {
            BuiltInRole::Researcher => RESEARCHER_ROLE_TEMPLATE,
            BuiltInRole::Operator => OPERATOR_ROLE_TEMPLATE,
            BuiltInRole::Builder => BUILDER_ROLE_TEMPLATE,
            BuiltInRole::Verifier => VERIFIER_ROLE_TEMPLATE,
            BuiltInRole::General => GENERAL_ROLE_TEMPLATE,
            BuiltInRole::ResearchScientist => RESEARCH_SCIENTIST_PROFILE.template,
            BuiltInRole::SoftwareEngineer => SOFTWARE_ENGINEER_PROFILE.template,
            BuiltInRole::OperationsSpecialist => OPERATIONS_SPECIALIST_PROFILE.template,
        }
    }

    pub fn allowed_tools(&self) -> &'static [&'static str] {
        match self {
            BuiltInRole::Researcher => RESEARCHER_ALLOWED_TOOLS,
            BuiltInRole::Operator => OPERATOR_ALLOWED_TOOLS,
            BuiltInRole::Builder => BUILDER_ALLOWED_TOOLS,
            BuiltInRole::Verifier => VERIFIER_ALLOWED_TOOLS,
            BuiltInRole::General => GENERAL_ALLOWED_TOOLS,
            BuiltInRole::ResearchScientist => RESEARCH_SCIENTIST_PROFILE.allowed_tools,
            BuiltInRole::SoftwareEngineer => SOFTWARE_ENGINEER_PROFILE.allowed_tools,
            BuiltInRole::OperationsSpecialist => OPERATIONS_SPECIALIST_PROFILE.allowed_tools,
        }
    }

    pub fn default_limits(&self) -> RoleLimits {
        match self {
            BuiltInRole::Researcher => RoleLimits {
                max_tool_steps: 8,
                max_duration_secs: 90,
            },
            BuiltInRole::Operator => RoleLimits {
                max_tool_steps: 10,
                max_duration_secs: 120,
            },
            BuiltInRole::Builder => RoleLimits {
                max_tool_steps: 12,
                max_duration_secs: 150,
            },
            BuiltInRole::Verifier => RoleLimits {
                max_tool_steps: 6,
                max_duration_secs: 60,
            },
            BuiltInRole::General => RoleLimits {
                max_tool_steps: 10,
                max_duration_secs: 120,
            },
            BuiltInRole::ResearchScientist => RESEARCH_SCIENTIST_PROFILE.default_limits,
            BuiltInRole::SoftwareEngineer => SOFTWARE_ENGINEER_PROFILE.default_limits,
            BuiltInRole::OperationsSpecialist => OPERATIONS_SPECIALIST_PROFILE.default_limits,
        }
    }
}

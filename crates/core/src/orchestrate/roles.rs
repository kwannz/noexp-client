//! 职责：组合内置子代理角色（`BuiltInRole`）与用户自定义角色（`CustomRoleConfig`）的列表展示、合法工具集校验与运行时解析。
//! 边界与依赖：位于 `crates/core/src/orchestrate`（Layer 3），向下组合 `crate::prompt::custom_roles` 与 `crate::tools`（Layer 1）及 `kernel`。
//! 核心不变量/约束：任何子代理或自定义角色严禁获授权限提升工具（`delegate`）；MCP 工具统一按 `pi` 原生 `mcp__<server>__<tool>` 命名空间登记。

use kernel::pi::{format_mcp_tool_name, PiBuiltinTool};
use kernel::{AppError, AppResult, CustomRoleConfig, PluginStatus, Store};

use crate::prompt::custom_roles::{format_custom_role_l3_prompt, validate_custom_role};
use crate::tools::delegate::{
    BuiltInRole, MAX_DELEGATE_DURATION_SECS, MAX_DELEGATE_TOOL_STEPS, MIN_DELEGATE_DURATION_SECS,
    MIN_DELEGATE_TOOL_STEPS,
};
use crate::tools::registry::{self, ToolPermission};
use crate::tools::spec::all_canonical_tool_specs;

fn is_escalation_tool(name: &str) -> bool {
    registry::lookup(name).is_some_and(|tool| tool.permission == ToolPermission::Escalation)
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct AgentRoleInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub system_prompt: String,
    pub allowed_tools: Vec<String>,
    pub max_tool_steps: u32,
    #[ts(type = "number")]
    pub max_duration_secs: u64,
    pub is_builtin: bool,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub template_version: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ResolvedRoleProfile {
    pub id: String,
    pub display_name: String,
    pub l3_prompt: String,
    pub allowed_tools: Vec<String>,
    pub default_max_steps: u32,
    pub default_max_duration_secs: u64,
    pub builtin: Option<BuiltInRole>,
    pub custom: Option<CustomRoleConfig>,
}

fn valid_child_role_tool_names(store: &dyn Store) -> AppResult<Vec<String>> {
    let mut names: Vec<String> = [
        PiBuiltinTool::Read,
        PiBuiltinTool::Write,
        PiBuiltinTool::Edit,
        PiBuiltinTool::Bash,
    ]
    .into_iter()
    .map(|t| t.as_str().to_string())
    .collect();

    for spec in all_canonical_tool_specs() {
        if !is_escalation_tool(spec.name) && !names.iter().any(|n| n == spec.name) {
            names.push(spec.name.to_string());
        }
    }
    for plugin in store.list_plugins()? {
        if plugin.status != PluginStatus::Enabled {
            continue;
        }
        for tool in plugin.tools {
            let qname = format_mcp_tool_name(&plugin.manifest.id, &tool.name);
            if !names.contains(&qname) {
                names.push(qname);
            }
        }
    }
    Ok(names)
}

/// Lists all built-in roles followed by persisted user-defined custom roles.
pub fn list_all_agent_roles(store: &dyn Store) -> AppResult<Vec<AgentRoleInfo>> {
    let mut roles: Vec<AgentRoleInfo> = BuiltInRole::ALL
        .iter()
        .map(|r| {
            let limits = r.default_limits();
            AgentRoleInfo {
                id: r.as_str().to_string(),
                name: r.display_name().to_string(),
                description: format!("Built-in {} role (read-only)", r.display_name()),
                system_prompt: r.prompt_template().to_string(),
                allowed_tools: r.allowed_tools().iter().map(|s| (*s).to_string()).collect(),
                max_tool_steps: limits.max_tool_steps,
                max_duration_secs: limits.max_duration_secs,
                is_builtin: true,
                template_version: Some(r.template_version().to_string()),
            }
        })
        .collect();

    for custom in store.list_custom_roles()? {
        roles.push(AgentRoleInfo {
            id: custom.id,
            name: custom.name,
            description: custom.description,
            system_prompt: custom.system_prompt,
            allowed_tools: custom.allowed_tools,
            max_tool_steps: custom.max_tool_steps,
            max_duration_secs: custom.max_duration_secs,
            is_builtin: false,
            template_version: None,
        });
    }
    Ok(roles)
}

/// Validates a custom role against active tool registry and global limits, then persists it.
pub fn validate_and_save_custom_role(
    store: &dyn Store,
    role: &CustomRoleConfig,
) -> AppResult<CustomRoleConfig> {
    let valid_tools = valid_child_role_tool_names(store)?;
    validate_custom_role(
        role,
        &valid_tools,
        &is_escalation_tool,
        MIN_DELEGATE_TOOL_STEPS,
        MAX_DELEGATE_TOOL_STEPS,
        MIN_DELEGATE_DURATION_SECS,
        MAX_DELEGATE_DURATION_SECS,
    )?;
    store.save_custom_role(role)
}

/// Resolves a role string to either one of the built-in roles or a persisted custom role.
pub fn resolve_agent_role(store: &dyn Store, raw_role: &str) -> AppResult<ResolvedRoleProfile> {
    if let Some(builtin) = BuiltInRole::from_str_name(raw_role) {
        let limits = builtin.default_limits();
        return Ok(ResolvedRoleProfile {
            id: builtin.as_str().to_string(),
            display_name: builtin.display_name().to_string(),
            l3_prompt: builtin.prompt_template().to_string(),
            allowed_tools: builtin
                .allowed_tools()
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            default_max_steps: limits.max_tool_steps,
            default_max_duration_secs: limits.max_duration_secs,
            builtin: Some(builtin),
            custom: None,
        });
    }
    let wanted = raw_role.trim();
    for custom in store.list_custom_roles()? {
        if custom.id.eq_ignore_ascii_case(wanted) || custom.name.eq_ignore_ascii_case(wanted) {
            return Ok(ResolvedRoleProfile {
                id: custom.id.clone(),
                display_name: custom.name.clone(),
                l3_prompt: format_custom_role_l3_prompt(&custom),
                allowed_tools: custom.allowed_tools.clone(),
                default_max_steps: custom.max_tool_steps,
                default_max_duration_secs: custom.max_duration_secs,
                builtin: None,
                custom: Some(custom),
            });
        }
    }
    Err(AppError::InvalidInput(format!(
        "Unknown role '{raw_role}'. Use one of researcher/operator/builder/verifier/general or a saved custom role ID."
    )))
}

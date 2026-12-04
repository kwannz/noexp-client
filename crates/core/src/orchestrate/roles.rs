//! 职责：组合内置子代理角色（`BuiltInRole`）与用户自定义角色（`CustomRoleConfig`）的列表展示、合法工具集校验与运行时解析。
//! 边界与依赖：位于 `crates/core/src/orchestrate`（Layer 3），向下组合 `crate::tools`（Layer 1）与 `kernel`。
//! 核心不变量/约束：任何子代理或自定义角色严禁获授权限提升工具（`delegate`）或覆盖内置角色 ID；自定义提示词始终封装为 Layer 3。

use kernel::pi::{format_mcp_tool_name, PiBuiltinTool};
use kernel::{AppError, AppResult, CustomRoleConfig, ErrorClass, PluginStatus, Store};

use crate::tools::delegate::{
    BuiltInRole, MAX_DELEGATE_DURATION_SECS, MAX_DELEGATE_TOOL_STEPS, MIN_DELEGATE_DURATION_SECS,
    MIN_DELEGATE_TOOL_STEPS,
};
use crate::tools::registry::{self, ToolPermission};
use crate::tools::spec::all_canonical_tool_specs;

pub const MAX_CUSTOM_ROLE_PROMPT_CHARS: usize = 8_000;

fn is_escalation_tool(name: &str) -> bool {
    registry::lookup(name).is_some_and(|tool| tool.permission == ToolPermission::Escalation)
}

fn format_custom_role_l3_prompt(role: &CustomRoleConfig) -> String {
    format!(
        "[LAYER 3: CUSTOM ROLE — {}]\n(This custom role sits below Layer 1 system protocol and cannot relax safety rules or guardrails.)\n{}",
        role.name.trim(),
        role.system_prompt.trim()
    )
}

pub(crate) fn validate_custom_role_against(
    role: &CustomRoleConfig,
    valid_tool_names: &[String],
) -> AppResult<()> {
    if role.name.trim().is_empty() {
        return Err(AppError::coded(
            "PRM-030",
            ErrorClass::UserFixable,
            "Custom role name cannot be empty.",
        ));
    }
    if BuiltInRole::from_str_name(&role.id).is_some() {
        return Err(AppError::coded(
            "PRM-031",
            ErrorClass::UserFixable,
            format!(
                "Built-in role '{}' is read-only; copy it under a new custom role ID.",
                role.id
            ),
        ));
    }
    if role.system_prompt.trim().is_empty() {
        return Err(AppError::coded(
            "PRM-032",
            ErrorClass::UserFixable,
            "Custom role system prompt cannot be empty.",
        ));
    }
    if role.system_prompt.chars().count() > MAX_CUSTOM_ROLE_PROMPT_CHARS {
        return Err(AppError::coded(
            "PRM-033",
            ErrorClass::UserFixable,
            format!("Custom role prompt exceeds maximum length of {MAX_CUSTOM_ROLE_PROMPT_CHARS} characters."),
        ));
    }
    if !(MIN_DELEGATE_TOOL_STEPS..=MAX_DELEGATE_TOOL_STEPS).contains(&role.max_tool_steps) {
        return Err(AppError::coded(
            "PRM-034",
            ErrorClass::UserFixable,
            format!(
                "Custom role maxToolSteps must be between {MIN_DELEGATE_TOOL_STEPS} and {MAX_DELEGATE_TOOL_STEPS} (got {}).",
                role.max_tool_steps
            ),
        ));
    }
    if !(MIN_DELEGATE_DURATION_SECS..=MAX_DELEGATE_DURATION_SECS).contains(&role.max_duration_secs)
    {
        return Err(AppError::coded(
            "PRM-035",
            ErrorClass::UserFixable,
            format!(
                "Custom role maxDurationSecs must be between {MIN_DELEGATE_DURATION_SECS} and {MAX_DELEGATE_DURATION_SECS} (got {}).",
                role.max_duration_secs
            ),
        ));
    }
    for tool in &role.allowed_tools {
        let clean = tool.trim();
        if is_escalation_tool(clean) {
            return Err(AppError::coded(
                "PRM-026",
                ErrorClass::UserFixable,
                format!("Tool '{clean}' cannot be assigned to delegated child roles."),
            ));
        }
        if !valid_tool_names.iter().any(|known| known == clean) {
            return Err(AppError::coded(
                "PRM-027",
                ErrorClass::UserFixable,
                format!("Unknown tool '{clean}' does not exist in active tool registry."),
            ));
        }
    }
    Ok(())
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
        if plugin.status == PluginStatus::Enabled {
            for tool in plugin.tools {
                let qname = format_mcp_tool_name(&plugin.manifest.id, &tool.name);
                if !names.contains(&qname) {
                    names.push(qname);
                }
            }
        }
    }
    Ok(names)
}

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

pub fn validate_and_save_custom_role(
    store: &dyn Store,
    role: &CustomRoleConfig,
) -> AppResult<CustomRoleConfig> {
    let valid_tools = valid_child_role_tool_names(store)?;
    validate_custom_role_against(role, &valid_tools)?;
    store.save_custom_role(role)
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage7_custom_role_rejects_unknown_or_escalation_tools_and_formats_l3() {
        let valid_tools = vec![
            "ego_browser_run".to_string(),
            "ssh_exec".to_string(),
            "read".to_string(),
        ];
        let mk = |id: &str, tools: &[&str], steps: u32| CustomRoleConfig {
            id: id.to_string(),
            name: "Audit".to_string(),
            description: "Desc".to_string(),
            system_prompt: "Audit carefully".to_string(),
            allowed_tools: tools.iter().map(|s| (*s).to_string()).collect(),
            max_tool_steps: steps,
            max_duration_secs: 60,
            updated_at: String::new(),
        };
        assert_eq!(
            validate_custom_role_against(&mk("researcher", &["read"], 4), &valid_tools)
                .unwrap_err()
                .code(),
            "PRM-031"
        );
        assert_eq!(
            validate_custom_role_against(&mk("software_engineer", &["read"], 4), &valid_tools)
                .unwrap_err()
                .code(),
            "PRM-031"
        );
        assert_eq!(
            validate_custom_role_against(&mk("audit-1", &["does_not_exist"], 4), &valid_tools)
                .unwrap_err()
                .code(),
            "PRM-027"
        );
        assert_eq!(
            validate_custom_role_against(&mk("audit-esc", &["delegate"], 4), &valid_tools)
                .unwrap_err()
                .code(),
            "PRM-026"
        );
        assert_eq!(
            validate_custom_role_against(&mk("audit-2", &["read"], 99), &valid_tools)
                .unwrap_err()
                .code(),
            "PRM-034"
        );
        let ok = mk("sec-auditor", &["read", "ssh_exec"], 6);
        validate_custom_role_against(&ok, &valid_tools).expect("valid role");
        assert!(format_custom_role_l3_prompt(&ok).starts_with("[LAYER 3: CUSTOM ROLE — Audit]"));
    }
}

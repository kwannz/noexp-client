//! 职责：构造第一方桥接工具的 JSON Schema 声明（`ToolSpec`）与按会话能力开关筛选的活动工具表。
//! 边界与依赖：位于 `crates/core/src/tools`（Layer 1），仅引用同目录 `registry` 与 `delegate`。
//! 核心不变量/约束：工具名恒引用 `registry.rs` 常量，不复制字符串字面量。

use serde_json::{json, Value};

use crate::tools::delegate::BuiltInRole;
use crate::tools::registry::{
    ToolDescriptor, ALL_TOOLS, DELEGATE_TOOL_NAME, EGO_BROWSER_RUN, EGO_BROWSER_RUN_TOOL_NAME,
    REMEMBER, REMEMBER_TOOL_NAME, SSH_EXEC, SSH_EXEC_TOOL_NAME,
};

#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub parameters: Value,
}

#[cfg(test)]
pub(crate) fn response_tools(specs: &[ToolSpec]) -> Vec<Value> {
    specs
        .iter()
        .map(|tool| {
            json!({
                "type": "function",
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.parameters,
                "strict": false
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActiveToolFlags {
    pub enable_browser: bool,
    pub enable_ssh: bool,
    pub has_writable_palace: bool,
}

pub fn active_tool_specs_with_flags(flags: ActiveToolFlags) -> Vec<ToolSpec> {
    let offered: [(bool, &ToolDescriptor); 3] = [
        (flags.enable_browser, &EGO_BROWSER_RUN),
        (flags.enable_ssh, &SSH_EXEC),
        (flags.has_writable_palace, &REMEMBER),
    ];
    offered
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, tool)| tool.spec(&flags))
        .collect()
}

pub(crate) fn all_canonical_tool_specs() -> Vec<ToolSpec> {
    let flags = ActiveToolFlags {
        enable_browser: true,
        enable_ssh: true,
        has_writable_palace: true,
    };
    ALL_TOOLS.iter().map(|t| t.spec(&flags)).collect()
}

pub(crate) fn ego_browser_run_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: EGO_BROWSER_RUN_TOOL_NAME,
        description: "Execute a compound batch of structured browser actions (navigate, wait, fill, click, snapshot, screenshot) inside the conversation's persistent browsing space.",
        parameters: json!({
            "type": "object",
            "properties": {
                "space_id": { "type": "string" },
                "actions": { "type": "array", "items": { "type": "object" } },
                "capture_screenshot": { "type": "boolean" },
                "task_done_cleanup": { "type": "boolean" },
                "finish_space": { "type": "boolean" }
            },
            "required": ["actions"],
            "additionalProperties": false
        }),
    }
}

pub(crate) fn ssh_exec_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: SSH_EXEC_TOOL_NAME,
        description: "Execute a shell command on a user-configured SSH host.",
        parameters: json!({
            "type": "object",
            "properties": {
                "profile_id": { "type": "string" },
                "command": { "type": "string" }
            },
            "required": ["profile_id", "command"],
            "additionalProperties": false
        }),
    }
}

pub(crate) fn remember_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    ToolSpec {
        name: REMEMBER_TOOL_NAME,
        description: "Save a durable fact or user preference into the conversation's default writable Memory Palace.",
        parameters: json!({
            "type": "object",
            "properties": {
                "content": { "type": "string" },
                "room": { "type": "string" },
                "palace": { "type": "string" }
            },
            "required": ["content"],
            "additionalProperties": false
        }),
    }
}

pub(crate) fn delegate_tool_spec(_: &ActiveToolFlags) -> ToolSpec {
    let roles: Vec<&str> = BuiltInRole::ALL.iter().map(BuiltInRole::as_str).collect();
    ToolSpec {
        name: DELEGATE_TOOL_NAME,
        description: "Delegate a bounded sub-task to an isolated sub-agent role.",
        parameters: json!({
            "type": "object",
            "properties": {
                "task": { "type": "string" },
                "role": { "type": "string", "enum": roles },
                "acceptance_criteria": { "type": "string" },
                "max_tool_steps": { "type": "integer" },
                "max_duration_secs": { "type": "integer" }
            },
            "required": ["task", "role"],
            "additionalProperties": false
        }),
    }
}

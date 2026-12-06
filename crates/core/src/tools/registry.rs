//! 职责：唯一第一方桥接工具名注册表（CORE-02），集中维护 7 个桥接产品工具名称常量与子代理权限。
//! 边界与依赖：位于 `crates/core/src/tools`（Layer 1），受 `pnpm check` 规则 20（`check-tool-names.mjs`）静态保护。
//! 核心不变量/约束：内置桥接工具名字符串字面量仅允许出现在本文件中；子代理永远不得获授 `ToolPermission::Escalation` 工具。

pub const EGO_BROWSER_RUN_TOOL_NAME: &str = "ego_browser_run";
pub const SSH_EXEC_TOOL_NAME: &str = "ssh_exec";
pub const REMEMBER_TOOL_NAME: &str = "remember";
pub const DELEGATE_TOOL_NAME: &str = "delegate";
pub const COMPUTER_OBSERVE_TOOL_NAME: &str = "computer_observe";
pub const COMPUTER_ACT_TOOL_NAME: &str = "computer_act";
pub const COMPUTER_SCREENSHOT_TOOL_NAME: &str = "computer_screenshot";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToolPermission {
    Browse,
    RemoteExec,
    MemoryWrite,
    Desktop,
    Escalation,
}

pub(crate) struct ToolDescriptor {
    pub(crate) name: &'static str,
    pub(crate) permission: ToolPermission,
}

pub(crate) static ALL_TOOLS: [ToolDescriptor; 7] = [
    ToolDescriptor {
        name: EGO_BROWSER_RUN_TOOL_NAME,
        permission: ToolPermission::Browse,
    },
    ToolDescriptor {
        name: SSH_EXEC_TOOL_NAME,
        permission: ToolPermission::RemoteExec,
    },
    ToolDescriptor {
        name: REMEMBER_TOOL_NAME,
        permission: ToolPermission::MemoryWrite,
    },
    ToolDescriptor {
        name: DELEGATE_TOOL_NAME,
        permission: ToolPermission::Escalation,
    },
    ToolDescriptor {
        name: COMPUTER_OBSERVE_TOOL_NAME,
        permission: ToolPermission::Desktop,
    },
    ToolDescriptor {
        name: COMPUTER_ACT_TOOL_NAME,
        permission: ToolPermission::Desktop,
    },
    ToolDescriptor {
        name: COMPUTER_SCREENSHOT_TOOL_NAME,
        permission: ToolPermission::Desktop,
    },
];

pub(crate) fn lookup(name: &str) -> Option<&'static ToolDescriptor> {
    ALL_TOOLS.iter().find(|t| t.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestrate::roles::validate_and_save_custom_role;
    use kernel::CustomRoleConfig;
    use store::SqliteStore;

    #[test]
    fn role_validation_keeps_active_tools_and_rejects_escalation_and_retired_tools() {
        let dir = tempfile::tempdir().expect("temporary role database");
        let store = SqliteStore::open(dir.path().join("roles.sqlite")).expect("SQLite store");
        let mut role = CustomRoleConfig {
            id: "audit".into(),
            name: "Audit".into(),
            description: String::new(),
            system_prompt: "Inspect the assigned task.".into(),
            allowed_tools: [
                EGO_BROWSER_RUN_TOOL_NAME,
                SSH_EXEC_TOOL_NAME,
                REMEMBER_TOOL_NAME,
                COMPUTER_OBSERVE_TOOL_NAME,
                COMPUTER_ACT_TOOL_NAME,
                COMPUTER_SCREENSHOT_TOOL_NAME,
                "read",
                "write",
                "edit",
                "bash",
            ]
            .map(str::to_owned)
            .to_vec(),
            max_tool_steps: 4,
            max_duration_secs: 60,
            updated_at: String::new(),
        };
        let saved = validate_and_save_custom_role(&store, &role).expect("active tools accepted");
        for (tool, code) in [
            (DELEGATE_TOOL_NAME, "PRM-026"),
            ("workspace_run_command", "PRM-027"),
            ("fetch_ref", "PRM-027"),
            ("unknown_tool", "PRM-027"),
        ] {
            role.allowed_tools = vec![tool.into()];
            let err = validate_and_save_custom_role(&store, &role)
                .expect_err("invalid role must not replace persisted tools");
            assert_eq!(err.code(), code, "{tool}: {err}");
        }
        let persisted = store.list_custom_roles().expect("persisted role");
        assert_eq!(persisted.len(), 1);
        assert_eq!(persisted[0].allowed_tools, saved.allowed_tools);
    }
}

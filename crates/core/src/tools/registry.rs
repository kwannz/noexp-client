//! 职责：唯一第一方桥接工具名注册表（CORE-02），集中维护 7 个桥接产品工具名称常量、权限分级与声明描述子。
//! 边界与依赖：位于 `crates/core/src/tools`（Layer 1），受 `pnpm check` 规则 20（`check-tool-names.mjs`）静态保护。
//! 核心不变量/约束：内置桥接工具名字符串字面量仅允许出现在本文件中；子代理永远不得获授 `ToolPermission::Escalation` 工具。

use crate::tools::computer_tools::{
    computer_act_tool_spec, computer_observe_tool_spec, computer_screenshot_tool_spec,
};
use crate::tools::spec::{
    delegate_tool_spec, ego_browser_run_tool_spec, remember_tool_spec, ssh_exec_tool_spec,
    ActiveToolFlags, ToolSpec,
};

pub(crate) const EGO_BROWSER_RUN_TOOL_NAME: &str = "ego_browser_run";
pub(crate) const SSH_EXEC_TOOL_NAME: &str = "ssh_exec";
pub(crate) const REMEMBER_TOOL_NAME: &str = "remember";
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
    build_spec: fn(&ActiveToolFlags) -> ToolSpec,
    pub(crate) permission: ToolPermission,
}

impl ToolDescriptor {
    pub(crate) fn spec(&self, flags: &ActiveToolFlags) -> ToolSpec {
        (self.build_spec)(flags)
    }
}

const fn tool(
    name: &'static str,
    build_spec: fn(&ActiveToolFlags) -> ToolSpec,
    permission: ToolPermission,
) -> ToolDescriptor {
    ToolDescriptor {
        name,
        build_spec,
        permission,
    }
}

pub(crate) static EGO_BROWSER_RUN: ToolDescriptor = tool(
    EGO_BROWSER_RUN_TOOL_NAME,
    ego_browser_run_tool_spec,
    ToolPermission::Browse,
);
pub(crate) static SSH_EXEC: ToolDescriptor = tool(
    SSH_EXEC_TOOL_NAME,
    ssh_exec_tool_spec,
    ToolPermission::RemoteExec,
);
pub(crate) static REMEMBER: ToolDescriptor = tool(
    REMEMBER_TOOL_NAME,
    remember_tool_spec,
    ToolPermission::MemoryWrite,
);
pub(crate) static DELEGATE: ToolDescriptor = tool(
    DELEGATE_TOOL_NAME,
    delegate_tool_spec,
    ToolPermission::Escalation,
);
pub(crate) static COMPUTER_OBSERVE: ToolDescriptor = tool(
    COMPUTER_OBSERVE_TOOL_NAME,
    computer_observe_tool_spec,
    ToolPermission::Desktop,
);
pub(crate) static COMPUTER_ACT: ToolDescriptor = tool(
    COMPUTER_ACT_TOOL_NAME,
    computer_act_tool_spec,
    ToolPermission::Desktop,
);
pub(crate) static COMPUTER_SCREENSHOT: ToolDescriptor = tool(
    COMPUTER_SCREENSHOT_TOOL_NAME,
    computer_screenshot_tool_spec,
    ToolPermission::Desktop,
);

#[cfg(test)]
pub(crate) static COMPUTER_TOOLS: [&ToolDescriptor; 3] =
    [&COMPUTER_OBSERVE, &COMPUTER_ACT, &COMPUTER_SCREENSHOT];

pub(crate) static ALL_TOOLS: [&ToolDescriptor; 7] = [
    &EGO_BROWSER_RUN,
    &SSH_EXEC,
    &REMEMBER,
    &DELEGATE,
    &COMPUTER_OBSERVE,
    &COMPUTER_ACT,
    &COMPUTER_SCREENSHOT,
];

pub(crate) fn lookup(name: &str) -> Option<&'static ToolDescriptor> {
    ALL_TOOLS.iter().copied().find(|t| t.name == name)
}

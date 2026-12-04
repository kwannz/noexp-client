//! 职责：Layer 1 第一方领域工具模块入口（浏览器审查、SSH 连接池与重连、桌面窗口隐私控制、任务路由 ID 与子代理角色目录）。
//! 边界与依赖：位于 `crates/core/src/tools`（Layer 1），仅向下依赖 `kernel`、`crate::guard` 与 `crate::context`（Layer 0）。
//! 核心不变量/约束：工作区文件/终端工具与 MCP 客户端已收敛至受控 `pi` 侧车，此处仅保留宿主专有能力边界。

pub mod backoff;
pub mod browser_ssh;
pub mod computer_control;
pub mod computer_tools;
pub mod delegate;
pub mod registry;
pub mod routed_task_id;
pub mod spec;
pub mod ssh_manager;
pub mod ssh_reconnect;
pub mod ssh_trust;

pub use computer_control::{capture_authorized_screenshot, ComputerCallContext, ComputerControl};
pub use computer_tools::{
    execute_guarded_computer_action, list_permitted_computer_windows, snapshot_authorized_window,
    verify_computer_snapshot_after_capture, verify_computer_snapshot_result_privacy,
    verify_computer_target_privacy,
};
pub use delegate::{BuiltInRole, RoleLimits, ROLE_TEMPLATE_VERSION};
pub use registry::{
    COMPUTER_ACT_TOOL_NAME, COMPUTER_OBSERVE_TOOL_NAME, COMPUTER_SCREENSHOT_TOOL_NAME,
    DELEGATE_TOOL_NAME, EGO_BROWSER_RUN_TOOL_NAME, REMEMBER_TOOL_NAME, SSH_EXEC_TOOL_NAME,
};
pub use spec::{active_tool_specs_with_flags, ActiveToolFlags, ToolSpec};
pub use ssh_manager::{SshManager, DEFAULT_SSH_TIMEOUT_SECS, SSH_CANCELLED_REMOTE_NOTICE};
pub use ssh_trust::{
    build_trust_host_ask_request, request_trust_host_and_persist, HostKeyChallenge,
};

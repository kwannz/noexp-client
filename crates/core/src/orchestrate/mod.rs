//! 职责：Layer 3 编排支持模块入口，提供 5 字段 Cron 时间表解析与内置/自定义子代理角色目录管理。
//! 边界与依赖：位于 `crates/core/src/orchestrate`（Layer 3），仅向下引用 `prompt`、`tools` 与 `kernel`。
//! 核心不变量/约束：运行循环、并行工作树扇出与群聊编排已收敛至 `crates/app/src/pi/`。

pub mod cron;
pub mod roles;

pub use crate::tools::delegate::{BuiltInRole, RoleLimits};
pub use cron::{compute_next_trigger, compute_next_trigger_rfc3339, CronSchedule};
pub use roles::{
    list_all_agent_roles, resolve_agent_role, validate_and_save_custom_role, AgentRoleInfo,
    ResolvedRoleProfile,
};

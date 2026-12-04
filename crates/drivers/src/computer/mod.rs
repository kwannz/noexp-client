//! 职责：`cua-driver` 桌面控制驱动子模块入口，汇聚持久化 MCP 驱动、协议边界解析、截图限幅与无障碍树增量差异。
//! 边界与依赖：位于 `crates/drivers/src/computer`，仅向上暴露 `CuaDriver` 及树差异类型。
//! 核心不变量/约束：所有桌面控制统一收敛至持久化 `CuaDriver`，严禁在此层之外直接派生桌面控制子进程。

mod actions;
pub mod driver;
mod image;
mod protocol;
mod session;
pub mod tree_diff;

pub use driver::{
    resolve_cua_driver_binary, CuaDriver, CuaDriverConfig, DEFAULT_COMPUTER_TIMEOUT_MS,
};
pub use tree_diff::{
    compute_tree_diff, extract_opened_surfaces, CachedSnapshot, MAX_TREE_DIFF_ENTRIES,
};

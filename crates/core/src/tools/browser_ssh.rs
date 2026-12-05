//! 职责：浏览器动作安全审查入口（`browser_ssh::review`）。
//! 边界与依赖：位于 `crates/core/src/tools`（Layer 1），复用 `browser_review.rs`。
//! 核心不变量/约束：所有浏览器动作执行前强制经过站点权限、导航后复核与用户规则门禁。

#[path = "browser_review.rs"]
pub mod review;

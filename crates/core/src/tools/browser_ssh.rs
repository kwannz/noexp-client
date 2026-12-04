//! 职责：浏览器动作安全审查门面（`browser_ssh::review`）及桌面工具测试输出枚举。
//! 边界与依赖：位于 `crates/core/src/tools`（Layer 1），复用 `browser_review.rs`。
//! 核心不变量/约束：所有浏览器动作执行前强制经过站点权限、导航后复核与用户规则门禁。

#[path = "browser_review.rs"]
pub mod review;

#[cfg(test)]
#[allow(dead_code)]
#[derive(Debug)]
pub(crate) enum ToolExecOutcome {
    Output(String),
    Cancelled(Option<String>),
    Screenshot {
        output: String,
        image_data_url: String,
        digest: u64,
    },
}

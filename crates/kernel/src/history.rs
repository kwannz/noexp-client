//! 职责：定义回合撤销日志与逐块审阅的跨层契约。
//! 边界与依赖：只依赖序列化与绑定生成，不包含文件或数据库操作。
//! 核心不变量：撤销阶段显式单向推进；空目标表示回到首条消息之前。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum UndoStage {
    Pending,
    GitDone,
    Committed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UndoIntent {
    pub intent_id: String,
    pub conversation_id: String,
    pub target_pi_entry_id: Option<String>,
    pub target_git_ref: String,
    pub stage: UndoStage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum HunkDecision {
    Accept,
    Reject,
}

//! 职责：定义输入框提及目标与工作区索引的跨壳契约。
//! 边界与依赖：仅依赖 serde 与 ts-rs，由应用命令和输入框共同使用。
//! 核心不变量：目标通过判别联合区分；索引截断必须显式报告。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MentionTarget {
    File { path: String },
    Folder { path: String },
    Diff,
    Role { id: String },
    Skill { id: String },
    McpTool { name: String },
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceMentionIndex {
    pub targets: Vec<MentionTarget>,
    pub truncated: bool,
}

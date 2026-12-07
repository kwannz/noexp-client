//! 职责：定义随客户端内置分发的系统技能包（如 `pstack`）跨 crate 共享契约与偏好操作枚举。
//! 边界与依赖：位于 `crates/kernel`，仅依赖 `serde`、`ts_rs` 与 `crate::types::SkillCategory`，不涉及磁盘读写或运行时逻辑。
//! 核心不变量/约束：所有数值字段使用 `u32` 以保证导出 TypeScript 零 `bigint`；偏好状态与技能内容只通过显式契约跨越边界。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::types::SkillCategory;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SystemSkillKind {
    Orchestrator,
    Task,
    Principle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SystemSkillPackStatus {
    Ready,
    Unavailable { reason: String },
    Corrupted { code: String, reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SystemSkillSummary {
    pub id: String,
    pub pack_id: String,
    pub name: String,
    pub description: String,
    pub kind: SystemSkillKind,
    pub category: SkillCategory,
    pub slash_command: String,
    pub disable_model_invocation: bool,
    pub enabled: bool,
    pub reference_count: u32,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SystemSkillPreferences {
    #[serde(default = "default_true")]
    pub pack_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_route_mandate: bool,
    #[serde(default)]
    pub disabled_ids: Vec<String>,
}

impl Default for SystemSkillPreferences {
    fn default() -> Self {
        Self {
            pack_enabled: true,
            auto_route_mandate: true,
            disabled_ids: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SystemSkillsCatalog {
    pub status: SystemSkillPackStatus,
    pub pack_id: String,
    pub version: String,
    pub license: String,
    pub preferences: SystemSkillPreferences,
    pub skills: Vec<SystemSkillSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SystemSkillContent {
    pub id: String,
    pub slash_command: String,
    pub markdown: String,
    pub relative_files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SystemSkillPrefOp {
    SetPackEnabled { enabled: bool },
    SetAutoRouteMandate { enabled: bool },
    SetSkillEnabled { id: String, enabled: bool },
    ResetDefaults,
}

//! GC-01 multi-bot group chat contracts shared by store, core, app and the UI.
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::types::{ReasoningEffort, TokenUsage};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GroupBot {
    pub id: String,
    pub name: String,
    pub model_id: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub role: Option<String>,
    #[serde(default)]
    pub reasoning_effort: ReasoningEffort,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub palace_id: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum GroupMode {
    Mention { bots: Vec<String> },
    RoundRobin,
    Parallel,
    Moderator { moderator: String },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GroupMessageRequest {
    pub conversation_id: String,
    pub content: String,
    pub mode: GroupMode,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GroupTurnEnd {
    Completed,
    Failed { code: String, message: String },
    Cancelled,
    Unavailable { reason: String },
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GroupTurn {
    pub bot_id: String,
    #[ts(optional = nullable)]
    pub run_id: Option<String>,
    #[ts(optional = nullable)]
    pub message_id: Option<String>,
    pub end: GroupTurnEnd,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub usage: Option<TokenUsage>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GroupStop {
    Finished,
    TurnLimit,
    Cancelled,
    NeedsUser,
    ModeratorError { message: String },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GroupRoundStarted {
    pub round_id: String,
    pub user_message_id: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct GroupRoundPayload {
    pub round_id: String,
    pub conversation_id: String,
    pub turns: Vec<GroupTurn>,
    pub stop: GroupStop,
    #[serde(default)]
    pub notices: Vec<GroupNotice>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum GroupNotice {
    MemoryNotSaved { bot_id: String, code: String },
}

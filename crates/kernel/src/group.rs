//! 职责：定义 GC-01 多 Bot 群聊契约类型及 Orca 风格成员画像（专长、头像色、暂停态）的无损编解码器。
//! 边界与依赖：位于 `crates/kernel`，被 `store`、`core`、`app` 与前端绑定共享；不改变 `GroupBot` 结构字段或 SQLite DDL。
//! 核心不变量/约束：`parse_bot_profile_meta(encode_bot_profile_meta(m)) == m` 对任意 Unicode 字符串成立；纯字符串 `role` 保持原样兼容。
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::types::{Attachment, ReasoningEffort, TokenUsage};

const BOT_META_PREFIX: &str = "{\"$bot\":1,";

/// Orca-compatible per-bot profile metadata encoded losslessly inside `GroupBot.role`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotProfileMeta {
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub specialty: Option<String>,
    #[serde(default)]
    pub avatar_color: Option<String>,
    #[serde(default)]
    pub paused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_mcp: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_conversation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_key: Option<String>,
}

impl BotProfileMeta {
    /// Returns true when no extended Orca metadata fields are set beyond an optional plain `role`.
    pub fn is_plain(&self) -> bool {
        self.specialty.is_none()
            && self.avatar_color.is_none()
            && !self.paused
            && self.system_prompt.is_none()
            && self.allow_mcp.is_none()
            && self.home_conversation_id.is_none()
            && self.bot_key.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BotProfileEnvelope {
    #[serde(rename = "$bot")]
    version: u8,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    specialty: Option<String>,
    #[serde(default)]
    avatar_color: Option<String>,
    #[serde(default)]
    paused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    system_prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    allow_mcp: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    home_conversation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bot_key: Option<String>,
}

/// Decodes Orca bot metadata from `GroupBot.role`, treating legacy plain strings as `role` only.
pub fn parse_bot_profile_meta(raw: Option<&str>) -> BotProfileMeta {
    let Some(text) = raw else {
        return BotProfileMeta::default();
    };
    if text.starts_with(BOT_META_PREFIX) {
        if let Ok(env) = serde_json::from_str::<BotProfileEnvelope>(text) {
            if env.version == 1 {
                return BotProfileMeta {
                    role: env.role,
                    specialty: env.specialty,
                    avatar_color: env.avatar_color,
                    paused: env.paused,
                    system_prompt: env.system_prompt,
                    allow_mcp: env.allow_mcp,
                    home_conversation_id: env.home_conversation_id,
                    bot_key: env.bot_key,
                };
            }
        }
    }
    BotProfileMeta {
        role: Some(text.to_owned()),
        ..BotProfileMeta::default()
    }
}

/// Encodes Orca bot metadata into `GroupBot.role` without altering SQLite schema or plain role strings.
pub fn encode_bot_profile_meta(meta: &BotProfileMeta) -> Option<String> {
    let needs_envelope = !meta.is_plain()
        || meta
            .role
            .as_deref()
            .is_some_and(|r| r.starts_with(BOT_META_PREFIX));
    if !needs_envelope {
        return meta.role.clone();
    }
    let env = BotProfileEnvelope {
        version: 1,
        role: meta.role.clone(),
        specialty: meta.specialty.clone(),
        avatar_color: meta.avatar_color.clone(),
        paused: meta.paused,
        system_prompt: meta.system_prompt.clone(),
        allow_mcp: meta.allow_mcp,
        home_conversation_id: meta.home_conversation_id.clone(),
        bot_key: meta.bot_key.clone(),
    };
    serde_json::to_string(&env).ok()
}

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

impl GroupBot {
    /// Returns decoded Orca-compatible profile metadata for this group member.
    pub fn profile_meta(&self) -> BotProfileMeta {
        parse_bot_profile_meta(self.role.as_deref())
    }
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
    #[serde(default)]
    pub attachments: Vec<Attachment>,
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

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn opt_str() -> impl Strategy<Value = Option<String>> {
        prop_oneof![
            Just(None),
            any::<String>().prop_map(Some),
            any::<String>().prop_map(|s| Some(format!("{{\"$bot\":1,{s}"))),
        ]
    }

    proptest! {
        #[test]
        fn prop_bot_profile_meta_codec_is_lossless_bijection(
            role in opt_str(),
            specialty in opt_str(),
            avatar_color in opt_str(),
            paused in any::<bool>(),
            system_prompt in opt_str(),
            allow_mcp in proptest::option::of(any::<bool>()),
            home_conversation_id in opt_str(),
            bot_key in opt_str(),
        ) {
            let meta = BotProfileMeta {
                role,
                specialty,
                avatar_color,
                paused,
                system_prompt,
                allow_mcp,
                home_conversation_id,
                bot_key,
            };
            let encoded = encode_bot_profile_meta(&meta);
            let decoded = parse_bot_profile_meta(encoded.as_deref());
            prop_assert_eq!(decoded, meta);
        }
    }

    #[test]
    fn legacy_plain_role_stays_plain_string() {
        let meta = BotProfileMeta {
            role: Some("Systems architect".into()),
            ..BotProfileMeta::default()
        };
        assert!(meta.is_plain());
        assert_eq!(
            encode_bot_profile_meta(&meta).as_deref(),
            Some("Systems architect")
        );
        assert_eq!(parse_bot_profile_meta(Some("Systems architect")), meta);
    }
}

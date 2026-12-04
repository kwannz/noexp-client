//! 职责：管理群聊成员配置（`conversation_bots`，`GC-01`）与指定成员发言节点持久化。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo`、`crate::conversations::read_reasoning_effort` 与 `kernel::GroupBot`。
//! 核心不变量/约束：单群最多 8 名成员，成员 ID、不区分大小写昵称及绑定专属记忆宫殿均禁止重复；全量更新在单事务中完成。

use std::collections::HashSet;

use kernel::{AppError, AppResult, GroupBot, MessageNode, MessageRole};
use rusqlite::params;
use uuid::Uuid;

use crate::conversations::read_reasoning_effort;
use crate::repo::{exists_by_id, now_iso, opt_trimmed, query_vec, RowExt};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const MAX_GROUP_MEMBERS: usize = 8;

fn validate(bots: &[GroupBot]) -> AppResult<()> {
    if bots.len() > MAX_GROUP_MEMBERS {
        return Err(AppError::InvalidInput(format!(
            "A group can have at most {MAX_GROUP_MEMBERS} members"
        )));
    }
    let (mut ids, mut names, mut palaces) = (HashSet::new(), HashSet::new(), HashSet::new());
    for bot in bots {
        let name = bot.name.trim();
        if bot.id.trim().is_empty() || name.is_empty() || bot.model_id.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Each group member needs an ID, a name and a model".into(),
            ));
        }
        if !ids.insert(bot.id.as_str()) {
            return Err(AppError::InvalidInput(format!(
                "Group member ID {} is used twice",
                bot.id
            )));
        }
        if !names.insert(name.to_lowercase()) {
            return Err(AppError::InvalidInput(format!(
                "Group member name {name} is used twice"
            )));
        }
        if let Some(palace) = opt_trimmed(bot.palace_id.as_deref()) {
            if !palaces.insert(palace) {
                return Err(AppError::InvalidInput(
                    "Two group members cannot share one memory palace".into(),
                ));
            }
        }
    }
    Ok(())
}

impl SqliteStore {
    pub fn list_group_bots(&self, conversation_id: &str) -> AppResult<Vec<GroupBot>> {
        self.with_conn(|c| {
            query_vec(
                c,
                "SELECT id, name, model_id, role, reasoning_effort, palace_id FROM conversation_bots
                 WHERE conversation_id = ?1 ORDER BY position",
                params![conversation_id],
                |r| {
                    Ok(GroupBot {
                        id: r.col(0)?,
                        name: r.col(1)?,
                        model_id: r.col(2)?,
                        role: r.col(3)?,
                        reasoning_effort: read_reasoning_effort(r, 4).db()?,
                        palace_id: r.col(5)?,
                    })
                },
            )
        })
    }

    pub fn save_group_bots(&self, conversation_id: &str, bots: &[GroupBot]) -> AppResult<()> {
        validate(bots)?;
        self.in_tx(|tx| {
            if !exists_by_id(tx, "conversations", "id", conversation_id)? {
                return Err(AppError::NotFound(format!("Conversation not found: {conversation_id}")));
            }
            tx.execute("DELETE FROM conversation_bots WHERE conversation_id = ?1", params![conversation_id]).db()?;
            for (position, bot) in bots.iter().enumerate() {
                tx.execute(
                    "INSERT INTO conversation_bots (conversation_id, id, name, model_id, role, reasoning_effort, position, palace_id)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        conversation_id, bot.id, bot.name.trim(), bot.model_id.trim(), bot.role,
                        bot.reasoning_effort.as_str(), position as i64, bot.palace_id,
                    ],
                )
                .db()?;
            }
            Ok(())
        })
    }

    pub fn add_bot_reply(
        &self,
        conversation_id: &str,
        parent_id: &str,
        bot: &GroupBot,
        content: String,
    ) -> AppResult<MessageNode> {
        self.insert_message_node(&MessageNode {
            id: Uuid::new_v4().to_string(),
            conversation_id: conversation_id.to_string(),
            parent_id: Some(parent_id.to_string()),
            children_ids: Vec::new(),
            active_child_id: None,
            role: MessageRole::Assistant,
            model: Some(bot.model_id.clone()),
            bot_id: Some(bot.id.clone()),
            content,
            reasoning: None,
            reasoning_duration_ms: None,
            muted_from_context: false,
            token_count: 0,
            attachments: Vec::new(),
            token_usage: None,
            created_at: now_iso(),
        })
    }
}

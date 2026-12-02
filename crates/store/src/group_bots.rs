//! GC-01 group members, stored next to the conversation they belong to.
use std::collections::HashSet;

use chrono::Utc;
use rusqlite::params;
use uuid::Uuid;

use kernel::{AppError, AppResult, GroupBot, MessageNode, MessageRole};

use crate::conversations::read_reasoning_effort;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

/// Upper bound on members in one group.
const MAX_GROUP_MEMBERS: usize = 8;

fn validate(bots: &[GroupBot]) -> AppResult<()> {
    if bots.len() > MAX_GROUP_MEMBERS {
        return Err(AppError::InvalidInput(format!(
            "A group can have at most {MAX_GROUP_MEMBERS} members"
        )));
    }
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    let mut palaces = HashSet::new();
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
        if let Some(palace) = bot
            .palace_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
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
    pub(crate) fn read_group_bots(&self, conversation_id: &str) -> AppResult<Vec<GroupBot>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, model_id, role, reasoning_effort, palace_id FROM conversation_bots
             WHERE conversation_id = ?1 ORDER BY position",
        ).db()?;
        let rows = stmt
            .query_map(params![conversation_id], |row| {
                Ok(GroupBot {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    model_id: row.get(2)?,
                    role: row.get(3)?,
                    reasoning_effort: read_reasoning_effort(row, 4)?,
                    palace_id: row.get(5)?,
                })
            })
            .db()?;
        rows.collect::<rusqlite::Result<Vec<_>>>().db()
    }

    /// Replaces the whole member list in one transaction.
    pub(crate) fn replace_group_bots(
        &self,
        conversation_id: &str,
        bots: &[GroupBot],
    ) -> AppResult<()> {
        validate(bots)?;
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let exists: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM conversations WHERE id = ?1",
                params![conversation_id],
                |row| row.get(0),
            )
            .db()?;
        if exists == 0 {
            return Err(AppError::NotFound(format!(
                "Conversation not found: {conversation_id}"
            )));
        }
        tx.execute(
            "DELETE FROM conversation_bots WHERE conversation_id = ?1",
            params![conversation_id],
        )
        .db()?;
        for (position, bot) in bots.iter().enumerate() {
            tx.execute(
                "INSERT INTO conversation_bots (conversation_id, id, name, model_id, role, reasoning_effort, position, palace_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![conversation_id, bot.id, bot.name.trim(), bot.model_id.trim(), bot.role,
                    bot.reasoning_effort.as_str(), position as i64, bot.palace_id],
            ).db()?;
        }
        tx.commit().db()
    }

    /// An assistant node written by one group member.
    pub(crate) fn insert_bot_reply(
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
            created_at: Utc::now().to_rfc3339(),
        })
    }
}

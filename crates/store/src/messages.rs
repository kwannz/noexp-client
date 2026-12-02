use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};

use kernel::{estimate_message_tokens, AppError, AppResult};
use kernel::{Attachment, MessageNode, MessageRole, TokenUsage};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

impl SqliteStore {
    pub fn insert_message_node(&self, node: &MessageNode) -> AppResult<MessageNode> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;

        let persisted = insert_message_node(&tx, node)?;
        tx.commit().db()?;
        Ok(persisted)
    }

    pub fn update_message_content_and_usage(
        &self,
        message_id: &str,
        content: &str,
        reasoning: Option<&str>,
        token_usage: Option<&TokenUsage>,
    ) -> AppResult<MessageNode> {
        let token_usage_json = match token_usage {
            Some(usage) => Some(serde_json::to_string(usage)?),
            None => None,
        };
        let now = Utc::now().to_rfc3339();

        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;

        let existing: Option<(String, String)> = tx
            .query_row(
                "SELECT conversation_id, attachments_json FROM message_nodes WHERE id = ?1",
                params![message_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional().db()?;
        let (conv_id, attachments_json) = existing
            .ok_or_else(|| AppError::NotFound(format!("Message not found: {message_id}")))?;
        let attachments: Vec<Attachment> = serde_json::from_str(&attachments_json)?;
        let temp_node = MessageNode {
            id: message_id.to_string(),
            conversation_id: conv_id.clone(),
            parent_id: None,
            children_ids: Vec::new(),
            active_child_id: None,
            role: MessageRole::Assistant,
            model: None,
            bot_id: None,
            content: content.to_string(),
            reasoning: None,
            reasoning_duration_ms: None,
            muted_from_context: false,
            token_count: 0,
            attachments,
            token_usage: None,
            created_at: String::new(),
        };
        let computed_token_count = estimate_message_tokens(&temp_node);

        tx.execute(
            "UPDATE message_nodes
             SET content = ?1, reasoning = ?2, token_usage_json = ?3, token_count = ?4
             WHERE id = ?5",
            params![
                content,
                reasoning,
                token_usage_json,
                i64::from(computed_token_count),
                message_id
            ],
        ).db()?;
        tx.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, conv_id],
        ).db()?;
        tx.commit().db()?;
        drop(conn);

        self.get_message_node(message_id)
    }

    pub fn update_message_reasoning_duration(
        &self,
        message_id: &str,
        duration_ms: Option<u64>,
    ) -> AppResult<MessageNode> {
        let duration_i64 = duration_ms.map(|d| d as i64);
        let conn = self.lock_conn()?;
        let affected = conn.execute(
            "UPDATE message_nodes SET reasoning_duration_ms = ?1 WHERE id = ?2",
            params![duration_i64, message_id],
        ).db()?;
        drop(conn);
        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Message not found: {message_id}"
            )));
        }
        self.get_message_node(message_id)
    }

    pub fn get_message_node(&self, message_id: &str) -> AppResult<MessageNode> {
        let conn = self.lock_read_conn()?;
        let row = conn
            .query_row(
                "SELECT id, conversation_id, parent_id, children_ids_json, active_child_id,
                        role, model, content, reasoning, reasoning_duration_ms,
                        muted_from_context, token_count, attachments_json, token_usage_json, created_at, bot_id
                 FROM message_nodes WHERE id = ?1",
                params![message_id],
                row_to_raw_message,
            )
            .optional().db()?
            .ok_or_else(|| AppError::NotFound(format!("Message not found: {message_id}")))?;
        raw_message_to_node(row)
    }

    pub fn get_conversation_nodes(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>> {
        self.get_conversation(conversation_id)?;
        let conn = self.lock_read_conn()?;
        read_conversation_nodes(&conn, conversation_id)
    }

    /// M13 #2: Loads ONLY the active branch path + stored per-message `token_count`
    /// by following `root_message_id -> active_child_id` via primary-key lookups,
    /// avoiding full-tree loads and inactive sibling branches on the Send hot path.
    pub fn get_active_path_nodes(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>> {
        let conn = self.lock_read_conn()?;
        let root_id_opt: Option<Option<String>> = conn
            .query_row(
                "SELECT root_message_id FROM conversations WHERE id = ?1",
                params![conversation_id],
                |row| row.get(0),
            )
            .optional()
            .db()?;
        let Some(root_id) = root_id_opt.ok_or_else(|| {
            AppError::NotFound(format!("Conversation not found: {conversation_id}"))
        })?
        else {
            return Ok(Vec::new());
        };

        let mut stmt = conn
            .prepare_cached(
                "SELECT id, conversation_id, parent_id, children_ids_json, active_child_id,
                        role, model, content, reasoning, reasoning_duration_ms,
                        muted_from_context, token_count, attachments_json, token_usage_json, created_at, bot_id
                 FROM message_nodes
                 WHERE id = ?1 AND conversation_id = ?2",
            )
            .db()?;

        let mut path: Vec<MessageNode> = Vec::new();
        let mut visited = std::collections::HashSet::new();
        let mut current = Some(root_id);

        while let Some(id) = current {
            if !visited.insert(id.clone()) {
                break;
            }
            let raw = stmt
                .query_row(params![id, conversation_id], row_to_raw_message)
                .optional()
                .db()?;
            let raw_row = match raw {
                Some(r) => r,
                None => {
                    // Dangling active_child_id fallback: try newest surviving sibling of previous node.
                    let mut fallback = None;
                    if let Some(prev) = path.last() {
                        for cid in prev.children_ids.iter().rev() {
                            if visited.contains(cid) {
                                continue;
                            }
                            if let Some(found) = stmt
                                .query_row(params![cid, conversation_id], row_to_raw_message)
                                .optional()
                                .db()?
                            {
                                visited.insert(cid.clone());
                                fallback = Some(found);
                                break;
                            }
                        }
                    }
                    match fallback {
                        Some(r) => r,
                        None => break,
                    }
                }
            };
            let node = raw_message_to_node(raw_row)?;

            // Prefer `active_child_id` directly (0 extra queries in the common case);
            // only fall back to scanning `children_ids` if `active_child_id` is None.
            let next_id = if let Some(ref active_cid) = node.active_child_id {
                Some(active_cid.clone())
            } else {
                node.children_ids.last().cloned()
            };

            path.push(node);
            current = next_id;
        }
        Ok(path)
    }

    pub fn set_active_child(
        &self,
        conversation_id: &str,
        parent_id: &str,
        child_id: &str,
    ) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;

        let parent_row: Option<(String, String)> = tx
            .query_row(
                "SELECT conversation_id, children_ids_json
                 FROM message_nodes WHERE id = ?1",
                params![parent_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional().db()?;
        let (parent_conv, children_json) = parent_row
            .ok_or_else(|| AppError::NotFound(format!("Parent message not found: {parent_id}")))?;
        if parent_conv != conversation_id {
            return Err(AppError::InvalidInput(
                "Parent message does not belong to specified conversation".to_string(),
            ));
        }

        let children: Vec<String> = serde_json::from_str(&children_json)?;
        if !children.iter().any(|c| c == child_id) {
            return Err(AppError::InvalidInput(format!(
                "Child message {child_id} is not a child of {parent_id}"
            )));
        }

        let now = Utc::now().to_rfc3339();
        tx.execute(
            "UPDATE message_nodes SET active_child_id = ?1 WHERE id = ?2",
            params![child_id, parent_id],
        ).db()?;
        tx.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, conversation_id],
        ).db()?;
        tx.commit().db()?;
        Ok(())
    }

    /// Deletes a leaf message node (e.g. an empty failed/cancelled assistant placeholder)
    /// and detaches it cleanly from its parent's `children_ids` and `active_child_id`.
    pub fn delete_message_node(&self, message_id: &str) -> AppResult<bool> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;

        let existing: Option<(String, Option<String>, String)> = tx
            .query_row(
                "SELECT conversation_id, parent_id, children_ids_json
                 FROM message_nodes WHERE id = ?1",
                params![message_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .db()?;
        let Some((conversation_id, parent_id, children_json)) = existing else {
            return Ok(false);
        };
        let own_children: Vec<String> = serde_json::from_str(&children_json)?;
        if !own_children.is_empty() {
            return Err(AppError::InvalidInput(format!(
                "Cannot delete non-leaf message node {message_id} with {} child(ren)",
                own_children.len()
            )));
        }

        let now = Utc::now().to_rfc3339();
        if let Some(pid) = parent_id {
            let parent_row: Option<(String, Option<String>)> = tx
                .query_row(
                    "SELECT children_ids_json, active_child_id
                     FROM message_nodes WHERE id = ?1",
                    params![pid],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .db()?;
            if let Some((parent_children_json, active_child)) = parent_row {
                let mut children: Vec<String> = serde_json::from_str(&parent_children_json)?;
                children.retain(|cid| cid != message_id);
                let next_active = if active_child.as_deref() == Some(message_id) {
                    children.last().cloned()
                } else {
                    active_child
                };
                let updated_children_json = serde_json::to_string(&children)?;
                tx.execute(
                    "UPDATE message_nodes
                     SET children_ids_json = ?1, active_child_id = ?2
                     WHERE id = ?3",
                    params![updated_children_json, next_active, pid],
                )
                .db()?;
            }
        } else {
            tx.execute(
                "UPDATE conversations
                 SET root_message_id = NULL
                 WHERE id = ?1 AND root_message_id = ?2",
                params![conversation_id, message_id],
            )
            .db()?;
        }

        tx.execute(
            "DELETE FROM message_nodes WHERE id = ?1",
            params![message_id],
        )
        .db()?;
        tx.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, conversation_id],
        )
        .db()?;
        tx.commit().db()?;
        Ok(true)
    }

    pub fn set_message_muted(
        &self,
        conversation_id: &str,
        message_id: &str,
        muted: bool,
    ) -> AppResult<MessageNode> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;

        let existing_conv: Option<String> = tx
            .query_row(
                "SELECT conversation_id FROM message_nodes WHERE id = ?1",
                params![message_id],
                |row| row.get(0),
            )
            .optional().db()?;
        let existing_conv = existing_conv
            .ok_or_else(|| AppError::NotFound(format!("Message not found: {message_id}")))?;
        if existing_conv != conversation_id {
            return Err(AppError::InvalidInput(
                "Message does not belong to specified conversation".to_string(),
            ));
        }

        let now = Utc::now().to_rfc3339();
        tx.execute(
            "UPDATE message_nodes SET muted_from_context = ?1 WHERE id = ?2",
            params![if muted { 1_i64 } else { 0_i64 }, message_id],
        ).db()?;
        tx.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, conversation_id],
        ).db()?;
        tx.commit().db()?;
        drop(conn);

        self.get_message_node(message_id)
    }
}

struct RawMessageRow {
    id: String,
    conversation_id: String,
    parent_id: Option<String>,
    children_ids_json: String,
    active_child_id: Option<String>,
    role: String,
    model: Option<String>,
    content: String,
    reasoning: Option<String>,
    reasoning_duration_ms: Option<i64>,
    muted_from_context: i64,
    token_count: i64,
    attachments_json: String,
    token_usage_json: Option<String>,
    created_at: String,
    bot_id: Option<String>,
}

fn row_to_raw_message(row: &Row<'_>) -> rusqlite::Result<RawMessageRow> {
    Ok(RawMessageRow {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        parent_id: row.get(2)?,
        children_ids_json: row.get(3)?,
        active_child_id: row.get(4)?,
        role: row.get(5)?,
        model: row.get(6)?,
        content: row.get(7)?,
        reasoning: row.get(8)?,
        reasoning_duration_ms: row.get(9)?,
        muted_from_context: row.get(10)?,
        token_count: row.get(11)?,
        attachments_json: row.get(12)?,
        token_usage_json: row.get(13)?,
        created_at: row.get(14)?,
        bot_id: row.get(15)?,
    })
}

fn raw_message_to_node(raw: RawMessageRow) -> AppResult<MessageNode> {
    let children_ids: Vec<String> = serde_json::from_str(&raw.children_ids_json)?;
    let attachments: Vec<Attachment> = serde_json::from_str(&raw.attachments_json)?;
    let token_usage: Option<TokenUsage> = match raw.token_usage_json {
        Some(ref json) if !json.is_empty() => Some(serde_json::from_str(json)?),
        _ => None,
    };

    let mut node = MessageNode {
        id: raw.id,
        conversation_id: raw.conversation_id,
        parent_id: raw.parent_id,
        children_ids,
        active_child_id: raw.active_child_id,
        role: MessageRole::parse(&raw.role)?,
        model: raw.model,
        bot_id: raw.bot_id,
        content: raw.content,
        reasoning: raw.reasoning,
        reasoning_duration_ms: raw.reasoning_duration_ms.map(|v| v.max(0) as u64),
        muted_from_context: raw.muted_from_context != 0,
        token_count: raw.token_count.max(0) as u32,
        attachments,
        token_usage,
        created_at: raw.created_at,
    };
    if node.token_count == 0 {
        node.token_count = estimate_message_tokens(&node);
    }
    Ok(node)
}

pub(crate) fn insert_message_node(tx: &Transaction<'_>, node: &MessageNode) -> AppResult<MessageNode> {
    let existing_root: Option<Option<String>> = tx
        .query_row(
            "SELECT root_message_id FROM conversations WHERE id = ?1",
            params![node.conversation_id],
            |row| row.get(0),
        )
        .optional().db()?;
    let existing_root = existing_root.ok_or_else(|| {
        AppError::NotFound(format!("Conversation not found: {}", node.conversation_id))
    })?;

    let children_json = serde_json::to_string(&node.children_ids)?;
    let attachments_json = serde_json::to_string(&node.attachments)?;
    let token_usage_json = match &node.token_usage {
        Some(usage) => Some(serde_json::to_string(usage)?),
        None => None,
    };
    let duration_i64 = node.reasoning_duration_ms.map(|d| d as i64);
    let computed_token_count = if node.token_count > 0 {
        node.token_count
    } else {
        estimate_message_tokens(node)
    };

    tx.execute(
        "INSERT INTO message_nodes (
            id, conversation_id, parent_id, children_ids_json, active_child_id,
            role, model, content, reasoning, reasoning_duration_ms, muted_from_context,
            token_count, attachments_json, token_usage_json, created_at, bot_id
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            node.id,
            node.conversation_id,
            node.parent_id,
            children_json,
            node.active_child_id,
            node.role.as_str(),
            node.model,
            node.content,
            node.reasoning,
            duration_i64,
            if node.muted_from_context { 1_i64 } else { 0_i64 },
            i64::from(computed_token_count),
            attachments_json,
            token_usage_json,
            node.created_at,
            node.bot_id,
        ],
    ).db()?;

    let now = Utc::now().to_rfc3339();
    if let Some(parent_id) = &node.parent_id {
        let parent_row: Option<(String, String)> = tx
            .query_row(
                "SELECT conversation_id, children_ids_json
                 FROM message_nodes WHERE id = ?1",
                params![parent_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional().db()?;

        let (parent_conv_id, parent_children_json) = parent_row.ok_or_else(|| {
            AppError::NotFound(format!("Parent message not found: {parent_id}"))
        })?;

        if parent_conv_id != node.conversation_id {
            return Err(AppError::InvalidInput(
                "Parent message belongs to a different conversation".to_string(),
            ));
        }

        let mut children: Vec<String> = serde_json::from_str(&parent_children_json)?;
        if !children.iter().any(|c| c == &node.id) {
            children.push(node.id.clone());
        }
        let updated_children_json = serde_json::to_string(&children)?;
        tx.execute(
            "UPDATE message_nodes
             SET children_ids_json = ?1, active_child_id = ?2
             WHERE id = ?3",
            params![updated_children_json, node.id, parent_id],
        ).db()?;
        tx.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, node.conversation_id],
        ).db()?;
    } else if existing_root.is_none() {
        tx.execute(
            "UPDATE conversations
             SET root_message_id = ?1, updated_at = ?2
             WHERE id = ?3",
            params![node.id, now, node.conversation_id],
        ).db()?;
    } else {
        tx.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, node.conversation_id],
        ).db()?;
    }

    let mut persisted = node.clone();
    persisted.token_count = computed_token_count;
    Ok(persisted)
}

pub(crate) fn read_conversation_nodes(conn: &Connection, conversation_id: &str) -> AppResult<Vec<MessageNode>> {
    let mut stmt = conn.prepare(
        "SELECT id, conversation_id, parent_id, children_ids_json, active_child_id,
                role, model, content, reasoning, reasoning_duration_ms,
                muted_from_context, token_count, attachments_json, token_usage_json, created_at, bot_id
         FROM message_nodes
         WHERE conversation_id = ?1
         ORDER BY created_at ASC, rowid ASC",
    ).db()?;
    let rows = stmt.query_map(params![conversation_id], row_to_raw_message).db()?;
    let mut nodes = Vec::new();
    for row in rows {
        nodes.push(raw_message_to_node(row.db()?)?);
    }
    Ok(nodes)
}

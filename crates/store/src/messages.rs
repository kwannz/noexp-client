//! 职责：管理消息树节点（`message_nodes`）的读写、活跃路径游走（`M13 #2`）、叶子删除与静音标记持久化。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo`、`crate::message_tree` 与 `kernel::{MessageNode, MessageRole}`。
//! 核心不变量/约束：严禁删除非叶子节点；更新正文时同步重算包含 `run_items` 的总 `token_count`；切换静音必须递增 `context_epoch`。

use std::collections::HashSet;

use kernel::{
    estimate_message_tokens, message_token_count, AppError, AppResult, Attachment, MessageNode,
    MessageRole, TokenUsage,
};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};

use crate::message_tree::{load_branches, touch_conversation, write_branches};
use crate::repo::{exec_bool, now_iso, query_one, query_vec, RowExt};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const COLS: &str = "id, conversation_id, parent_id, children_ids_json, active_child_id,
    role, model, content, reasoning, reasoning_duration_ms,
    muted_from_context, token_count, attachments_json, token_usage_json, created_at, bot_id";

fn map_message(row: &Row<'_>) -> AppResult<MessageNode> {
    let token_usage: Option<TokenUsage> = match row.col::<Option<String>>(13)? {
        Some(ref s) if !s.is_empty() => Some(serde_json::from_str(s)?),
        _ => None,
    };
    let mut node = MessageNode {
        id: row.col(0)?,
        conversation_id: row.col(1)?,
        parent_id: row.col(2)?,
        children_ids: serde_json::from_str(&row.col::<String>(3)?)?,
        active_child_id: row.col(4)?,
        role: MessageRole::parse(&row.col::<String>(5)?)?,
        model: row.col(6)?,
        content: row.col(7)?,
        reasoning: row.col(8)?,
        reasoning_duration_ms: row.col::<Option<i64>>(9)?.map(|v| v.max(0) as u64),
        muted_from_context: row.bool_col(10)?,
        token_count: row.u32_col(11)?,
        attachments: serde_json::from_str(&row.col::<String>(12)?)?,
        token_usage,
        created_at: row.col(14)?,
        bot_id: row.col(15)?,
    };
    node.token_count = message_token_count(&node);
    Ok(node)
}

pub(crate) fn insert_message_node(
    tx: &Transaction<'_>,
    node: &MessageNode,
) -> AppResult<MessageNode> {
    let existing_root: Option<String> = query_one(
        tx,
        "SELECT root_message_id FROM conversations WHERE id = ?1",
        params![node.conversation_id],
        || format!("Conversation not found: {}", node.conversation_id),
        |r| r.col(0),
    )?;
    let children_json = serde_json::to_string(&node.children_ids)?;
    let attachments_json = serde_json::to_string(&node.attachments)?;
    let usage_json = node
        .token_usage
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let computed = message_token_count(node);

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
            node.reasoning_duration_ms.map(|d| d as i64),
            i64::from(node.muted_from_context),
            i64::from(computed),
            attachments_json,
            usage_json,
            node.created_at,
            node.bot_id,
        ],
    )
    .db()?;

    let now = now_iso();
    if let Some(pid) = &node.parent_id {
        let mut branches = load_branches(tx, pid)?
            .ok_or_else(|| AppError::NotFound(format!("Parent message not found: {pid}")))?;
        if branches.conversation_id != node.conversation_id {
            return Err(AppError::InvalidInput(
                "Parent message belongs to a different conversation".into(),
            ));
        }
        branches.attach(&node.id);
        write_branches(tx, pid, &branches)?;
        touch_conversation(tx, &node.conversation_id, &now)?;
    } else if existing_root.is_none() {
        tx.execute(
            "UPDATE conversations SET root_message_id = ?1, updated_at = ?2 WHERE id = ?3",
            params![node.id, now, node.conversation_id],
        )
        .db()?;
    } else {
        touch_conversation(tx, &node.conversation_id, &now)?;
    }

    Ok(MessageNode {
        token_count: computed,
        ..node.clone()
    })
}

pub(crate) fn read_conversation_nodes(
    conn: &Connection,
    conversation_id: &str,
) -> AppResult<Vec<MessageNode>> {
    let sql = format!("SELECT {COLS} FROM message_nodes WHERE conversation_id = ?1 ORDER BY created_at ASC, rowid ASC");
    query_vec(conn, &sql, params![conversation_id], map_message)
}

impl SqliteStore {
    pub fn insert_message_node(&self, node: &MessageNode) -> AppResult<MessageNode> {
        self.in_tx(|tx| insert_message_node(tx, node))
    }

    pub fn update_message_content_and_usage(
        &self,
        message_id: &str,
        content: &str,
        reasoning: Option<&str>,
        token_usage: Option<&TokenUsage>,
    ) -> AppResult<MessageNode> {
        let usage_json = token_usage.map(serde_json::to_string).transpose()?;
        self.in_tx(|tx| {
            let (conv_id, att_json): (String, String) = query_one(
                tx,
                "SELECT conversation_id, attachments_json FROM message_nodes WHERE id = ?1",
                params![message_id],
                || format!("Message not found: {message_id}"),
                |r| Ok((r.col(0)?, r.col(1)?)),
            )?;
            let attachments: Vec<Attachment> = serde_json::from_str(&att_json)?;
            let probe = MessageNode {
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
            let tokens = estimate_message_tokens(&probe)
                .saturating_add(crate::run_items::run_items_tokens(tx, message_id)?);
            tx.execute(
                "UPDATE message_nodes SET content = ?1, reasoning = ?2, token_usage_json = ?3, token_count = ?4 WHERE id = ?5",
                params![content, reasoning, usage_json, i64::from(tokens), message_id],
            )
            .db()?;
            touch_conversation(tx, &conv_id, &now_iso())
        })?;
        self.get_message_node(message_id)
    }

    pub fn update_message_reasoning_duration(
        &self,
        message_id: &str,
        duration_ms: Option<u64>,
    ) -> AppResult<MessageNode> {
        let ok = self.with_conn(|c| {
            exec_bool(
                c,
                "UPDATE message_nodes SET reasoning_duration_ms = ?1 WHERE id = ?2",
                params![duration_ms.map(|d| d as i64), message_id],
            )
        })?;
        if !ok {
            return Err(AppError::NotFound(format!(
                "Message not found: {message_id}"
            )));
        }
        self.get_message_node(message_id)
    }

    pub fn get_message_node(&self, message_id: &str) -> AppResult<MessageNode> {
        let sql = format!("SELECT {COLS} FROM message_nodes WHERE id = ?1");
        self.with_read(|c| {
            query_one(
                c,
                &sql,
                params![message_id],
                || format!("Message not found: {message_id}"),
                map_message,
            )
        })
    }

    pub fn get_conversation_nodes(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>> {
        self.get_conversation(conversation_id)?;
        self.with_read(|c| read_conversation_nodes(c, conversation_id))
    }

    pub fn get_active_path_nodes(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>> {
        self.with_read(|conn| {
            let Some(root_id): Option<String> = query_one(
                conn,
                "SELECT root_message_id FROM conversations WHERE id = ?1",
                params![conversation_id],
                || format!("Conversation not found: {conversation_id}"),
                |r| r.col(0),
            )?
            else {
                return Ok(Vec::new());
            };
            let sql =
                format!("SELECT {COLS} FROM message_nodes WHERE id = ?1 AND conversation_id = ?2");
            let mut stmt = conn.prepare_cached(&sql).db()?;
            let mut fetch = |id: &str| -> AppResult<Option<MessageNode>> {
                let mut rows = stmt.query(params![id, conversation_id]).db()?;
                rows.next().db()?.map(map_message).transpose()
            };
            let (mut path, mut visited, mut current) =
                (Vec::<MessageNode>::new(), HashSet::new(), Some(root_id));
            while let Some(id) = current.filter(|i| visited.insert(i.clone())) {
                let node = match fetch(&id)? {
                    Some(n) => n,
                    None => {
                        let mut fb = None;
                        if let Some(prev) = path.last() {
                            for cid in prev.children_ids.iter().rev() {
                                if !visited.contains(cid) {
                                    if let Some(found) = fetch(cid)? {
                                        visited.insert(cid.clone());
                                        fb = Some(found);
                                        break;
                                    }
                                }
                            }
                        }
                        match fb {
                            Some(n) => n,
                            None => break,
                        }
                    }
                };
                current = node
                    .active_child_id
                    .clone()
                    .or_else(|| node.children_ids.last().cloned());
                path.push(node);
            }
            Ok(path)
        })
    }

    pub fn set_active_child(
        &self,
        conversation_id: &str,
        parent_id: &str,
        child_id: &str,
    ) -> AppResult<()> {
        self.in_tx(|tx| {
            let mut branches = load_branches(tx, parent_id)?.ok_or_else(|| {
                AppError::NotFound(format!("Parent message not found: {parent_id}"))
            })?;
            if branches.conversation_id != conversation_id {
                return Err(AppError::InvalidInput(
                    "Parent message does not belong to specified conversation".into(),
                ));
            }
            branches.select(parent_id, child_id)?;
            write_branches(tx, parent_id, &branches)?;
            touch_conversation(tx, conversation_id, &now_iso())
        })
    }

    pub fn delete_message_node(&self, message_id: &str) -> AppResult<bool> {
        self.in_tx(|tx| {
            let Some((conv_id, parent_id, children_json)): Option<(String, Option<String>, String)> = tx
                .query_row(
                    "SELECT conversation_id, parent_id, children_ids_json FROM message_nodes WHERE id = ?1",
                    params![message_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .db()?
            else {
                return Ok(false);
            };
            let own_children: Vec<String> = serde_json::from_str(&children_json)?;
            if !own_children.is_empty() {
                return Err(AppError::InvalidInput(format!(
                    "Cannot delete non-leaf message node {message_id} with {} child(ren)",
                    own_children.len()
                )));
            }
            if let Some(pid) = parent_id {
                if let Some(mut b) = load_branches(tx, &pid)? {
                    b.detach(message_id);
                    write_branches(tx, &pid, &b)?;
                }
            } else {
                tx.execute(
                    "UPDATE conversations SET root_message_id = NULL WHERE id = ?1 AND root_message_id = ?2",
                    params![conv_id, message_id],
                )
                .db()?;
            }
            tx.execute("DELETE FROM message_nodes WHERE id = ?1", params![message_id]).db()?;
            touch_conversation(tx, &conv_id, &now_iso())?;
            Ok(true)
        })
    }

    pub fn set_message_muted(
        &self,
        conversation_id: &str,
        message_id: &str,
        muted: bool,
    ) -> AppResult<MessageNode> {
        self.in_tx(|tx| {
            let conv: String = query_one(
                tx,
                "SELECT conversation_id FROM message_nodes WHERE id = ?1",
                params![message_id],
                || format!("Message not found: {message_id}"),
                |r| r.col(0),
            )?;
            if conv != conversation_id {
                return Err(AppError::InvalidInput(
                    "Message does not belong to specified conversation".into(),
                ));
            }
            tx.execute(
                "UPDATE message_nodes SET muted_from_context = ?1 WHERE id = ?2",
                params![i64::from(muted), message_id],
            )
            .db()?;
            crate::request_usage::bump_context_epoch(tx, conversation_id)?;
            touch_conversation(tx, conversation_id, &now_iso())
        })?;
        self.get_message_node(message_id)
    }
}

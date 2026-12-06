//! 职责：管理消息树节点（`message_nodes`）、分支连接不变量（`Branches`）、树视图聚合、对话分叉（`fork_conversation`）与上下文 Token 预算计算。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo`、`crate::conversations`、`crate::context_store` 与 `kernel` 预算引擎。
//! 核心不变量/约束：严禁删除非叶子节点；`children_ids_json`/`active_child_id` 仅由 `Branches` 修改；分叉在 `Immediate` 事务内防环复制祖先链与 `run_items`。

use std::collections::{HashMap, HashSet};

use kernel::{
    effective_context, estimate_message_tokens, estimate_tokens, message_token_count, AppError,
    AppResult, Attachment, BudgetLayers, Conversation, ConversationTreeView, MessageNode,
    MessageRole, StreamingMessageSnapshot, TokenBudget, TokenUsage,
};
use rusqlite::{params, Connection, OptionalExtension, Row, Transaction};
use uuid::Uuid;

use crate::context_store::{bump_context_epoch, copy_run_items, run_items_tokens};
use crate::conversations::upsert_search_fts;
use crate::repo::{exec_bool, now_iso, query_one, query_vec, RowExt};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const COLS: &str = "id, conversation_id, parent_id, children_ids_json, active_child_id,
    role, model, content, reasoning, reasoning_duration_ms,
    muted_from_context, token_count, attachments_json, token_usage_json, created_at, bot_id";

pub(crate) struct Branches {
    pub(crate) conversation_id: String,
    children: Vec<String>,
    active: Option<String>,
}

impl Branches {
    pub(crate) fn contains(&self, child_id: &str) -> bool {
        self.children.iter().any(|c| c == child_id)
    }
    pub(crate) fn attach(&mut self, child_id: &str) {
        if !self.contains(child_id) {
            self.children.push(child_id.to_string());
        }
        self.active = Some(child_id.to_string());
    }
    pub(crate) fn detach(&mut self, child_id: &str) {
        self.children.retain(|c| c != child_id);
        if self.active.as_deref() == Some(child_id) {
            self.active = self.children.last().cloned();
        }
    }
    pub(crate) fn select(&mut self, parent_id: &str, child_id: &str) -> AppResult<()> {
        if !self.contains(child_id) {
            return Err(AppError::InvalidInput(format!(
                "Child message {child_id} is not a child of {parent_id}"
            )));
        }
        self.active = Some(child_id.to_string());
        Ok(())
    }
    pub(crate) fn replace(&mut self, old_id: &str, new_id: &str) {
        if let Some(slot) = self.children.iter_mut().find(|c| c.as_str() == old_id) {
            *slot = new_id.to_string();
        }
        if self.active.as_deref() == Some(old_id) {
            self.active = Some(new_id.to_string());
        }
    }
}

pub(crate) fn load_branches(tx: &Transaction<'_>, node_id: &str) -> AppResult<Option<Branches>> {
    tx.query_row(
        "SELECT conversation_id, children_ids_json, active_child_id FROM message_nodes WHERE id = ?1",
        params![node_id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)),
    )
    .optional()
    .db()?
    .map(|(conversation_id, children_json, active)| {
        Ok(Branches {
            conversation_id,
            children: serde_json::from_str(&children_json)?,
            active,
        })
    })
    .transpose()
}

pub(crate) fn write_branches(
    tx: &Transaction<'_>,
    node_id: &str,
    branches: &Branches,
) -> AppResult<()> {
    tx.execute(
        "UPDATE message_nodes SET children_ids_json = ?1, active_child_id = ?2 WHERE id = ?3",
        params![
            serde_json::to_string(&branches.children)?,
            branches.active,
            node_id
        ],
    )
    .db()
    .map(|_| ())
}

pub(crate) fn touch_conversation(
    tx: &Transaction<'_>,
    conversation_id: &str,
    now: &str,
) -> AppResult<()> {
    tx.execute(
        "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
        params![now, conversation_id],
    )
    .db()
    .map(|_| ())
}

pub(crate) fn blank_node(
    id: String,
    conversation_id: String,
    role: MessageRole,
    content: String,
) -> MessageNode {
    MessageNode {
        id,
        conversation_id,
        parent_id: None,
        children_ids: Vec::new(),
        active_child_id: None,
        role,
        model: None,
        bot_id: None,
        content,
        reasoning: None,
        reasoning_duration_ms: None,
        muted_from_context: false,
        token_count: 0,
        attachments: Vec::new(),
        token_usage: None,
        created_at: String::new(),
    }
}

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
    let mut existing_root: Option<String> = query_one(
        tx,
        "SELECT root_message_id FROM conversations WHERE id = ?1",
        params![node.conversation_id],
        || format!("Conversation not found: {}", node.conversation_id),
        |r| r.col(0),
    )?;
    if crate::undo::history_head(tx, &node.conversation_id)? == Some(None) {
        existing_root = None;
    }
    tx.execute(
        "DELETE FROM pi_history_heads WHERE conversation_id = ?1",
        [&node.conversation_id],
    )
    .db()?;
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
            serde_json::to_string(&node.children_ids)?,
            node.active_child_id,
            node.role.as_str(),
            node.model,
            node.content,
            node.reasoning,
            node.reasoning_duration_ms.map(|d| d as i64),
            i64::from(node.muted_from_context),
            i64::from(computed),
            serde_json::to_string(&node.attachments)?,
            node.token_usage
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?,
            node.created_at,
            node.bot_id,
        ],
    )
    .db()?;
    upsert_search_fts(
        tx,
        tx.last_insert_rowid(),
        &node.conversation_id,
        &node.content,
    )?;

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
    query_vec(
        conn,
        &format!("SELECT {COLS} FROM message_nodes WHERE conversation_id = ?1 ORDER BY created_at ASC, rowid ASC"),
        params![conversation_id],
        map_message,
    )
}

fn reconstruct_active_path(
    root_message_id: Option<&str>,
    nodes: &HashMap<String, MessageNode>,
) -> Vec<MessageNode> {
    let (mut path, mut visited, mut cur) = (
        Vec::new(),
        HashSet::new(),
        root_message_id.map(str::to_owned),
    );
    while let Some(id) = cur.filter(|i| visited.insert(i.clone())) {
        let Some(node) = nodes.get(&id) else {
            break;
        };
        cur = node
            .active_child_id
            .as_ref()
            .filter(|cid| nodes.contains_key(*cid))
            .cloned()
            .or_else(|| {
                node.children_ids
                    .iter()
                    .rev()
                    .find(|cid| nodes.contains_key(*cid))
                    .cloned()
            });
        path.push(node.clone());
    }
    path
}

impl SqliteStore {
    pub fn insert_message_node(&self, node: &MessageNode) -> AppResult<MessageNode> {
        self.in_tx(|tx| {
            tx.execute("UPDATE undo_intents SET redo_available = 0 WHERE conversation_id = ?1 AND redo_available = 1", [&node.conversation_id]).db()?;
            insert_message_node(tx, node)
        })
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
            let mut probe = blank_node(
                message_id.into(),
                conv_id.clone(),
                MessageRole::Assistant,
                content.into(),
            );
            probe.attachments = serde_json::from_str(&att_json)?;
            let tokens = estimate_message_tokens(&probe)
                .saturating_add(run_items_tokens(tx, message_id)?);
            let rowid: i64 = tx
                .query_row(
                    "UPDATE message_nodes SET content = ?1, reasoning = ?2, token_usage_json = ?3, token_count = ?4 WHERE id = ?5 RETURNING rowid",
                    params![content, reasoning, usage_json, i64::from(tokens), message_id],
                    |r| r.get(0),
                )
                .db()?;
            upsert_search_fts(tx, rowid, &conv_id, content)?;
            touch_conversation(tx, &conv_id, &now_iso())
        })?;
        self.get_message_node(message_id)
    }

    pub fn update_message_content_and_attachments(
        &self,
        message_id: &str,
        content: &str,
        attachments: &[Attachment],
        token_usage: Option<&TokenUsage>,
    ) -> AppResult<MessageNode> {
        let usage_json = token_usage.map(serde_json::to_string).transpose()?;
        let att_json = serde_json::to_string(attachments)?;
        self.in_tx(|tx| {
            let conv_id: String = query_one(
                tx,
                "SELECT conversation_id FROM message_nodes WHERE id = ?1",
                params![message_id],
                || format!("Message not found: {message_id}"),
                |r| r.col(0),
            )?;
            let mut probe = blank_node(
                message_id.into(),
                conv_id.clone(),
                MessageRole::Assistant,
                content.into(),
            );
            probe.attachments = attachments.to_vec();
            let tokens = estimate_message_tokens(&probe)
                .saturating_add(run_items_tokens(tx, message_id)?);
            let rowid: i64 = tx
                .query_row(
                    "UPDATE message_nodes SET content = ?1, attachments_json = ?2, token_usage_json = ?3, token_count = ?4 WHERE id = ?5 RETURNING rowid",
                    params![content, att_json, usage_json, i64::from(tokens), message_id],
                    |r| r.get(0),
                )
                .db()?;
            upsert_search_fts(tx, rowid, &conv_id, content)?;
            touch_conversation(tx, &conv_id, &now_iso())
        })?;
        self.get_message_node(message_id)
    }

    pub fn update_message_reasoning_duration(
        &self,
        message_id: &str,
        duration_ms: Option<u64>,
    ) -> AppResult<MessageNode> {
        if !self.with_conn(|c| {
            exec_bool(
                c,
                "UPDATE message_nodes SET reasoning_duration_ms = ?1 WHERE id = ?2",
                params![duration_ms.map(|d| d as i64), message_id],
            )
        })? {
            return Err(AppError::NotFound(format!(
                "Message not found: {message_id}"
            )));
        }
        self.get_message_node(message_id)
    }

    pub fn get_message_node(&self, message_id: &str) -> AppResult<MessageNode> {
        self.with_read(|c| {
            query_one(
                c,
                &format!("SELECT {COLS} FROM message_nodes WHERE id = ?1"),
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
            let history_head = crate::undo::history_head(conn, conversation_id)?;
            if history_head == Some(None) {
                return Ok(Vec::new());
            }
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
                stmt.query(params![id, conversation_id])
                    .db()?
                    .next()
                    .db()?
                    .map(map_message)
                    .transpose()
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
                        let Some(n) = fb else { break };
                        n
                    }
                };
                current = node
                    .active_child_id
                    .clone()
                    .or_else(|| node.children_ids.last().cloned());
                let reached_history_head =
                    history_head.as_ref().and_then(Option::as_deref) == Some(node.id.as_str());
                path.push(node);
                if reached_history_head {
                    break;
                }
            }
            Ok(path)
        })
    }

    pub fn get_active_path(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>> {
        self.get_active_path_nodes(conversation_id)
    }

    pub fn set_active_child(
        &self,
        conversation_id: &str,
        parent_id: &str,
        child_id: &str,
    ) -> AppResult<()> {
        self.in_tx(|tx| {
            tx.execute(
                "DELETE FROM pi_history_heads WHERE conversation_id = ?1",
                [conversation_id],
            )
            .db()?;
            let mut branches = load_branches(tx, parent_id)?.ok_or_else(|| {
                AppError::NotFound(format!("Parent message not found: {parent_id}"))
            })?;
            if branches.conversation_id != conversation_id {
                return Err(AppError::InvalidInput(
                    "Parent message does not belong to specified conversation".into(),
                ));
            }
            branches.select(parent_id, child_id)?;
            tx.execute("UPDATE undo_intents SET redo_available = 0 WHERE conversation_id = ?1 AND redo_available = 1", [conversation_id]).db()?;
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
            if let Some(rowid) = tx
                .query_row(
                    "DELETE FROM message_nodes WHERE id = ?1 RETURNING rowid",
                    params![message_id],
                    |r| r.get::<_, i64>(0),
                )
                .optional()
                .db()?
            {
                tx.execute(
                    "DELETE FROM session_search_fts WHERE rowid = ?1",
                    params![rowid],
                )
                .db()?;
            }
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
            bump_context_epoch(tx, conversation_id)?;
            touch_conversation(tx, conversation_id, &now_iso())
        })?;
        self.get_message_node(message_id)
    }

    pub fn get_tree_view(&self, conversation_id: &str) -> AppResult<ConversationTreeView> {
        let conversation = self.get_conversation(conversation_id)?;
        let nodes: HashMap<String, MessageNode> = self
            .get_conversation_nodes(conversation_id)?
            .into_iter()
            .map(|n| (n.id.clone(), n))
            .collect();
        let active_path = self.get_active_path_nodes(conversation_id)?;
        let budget = self.compute_budget_for(&conversation, &active_path)?;
        Ok(ConversationTreeView {
            draft: self.conversation_draft(conversation_id)?,
            interrupted_runs: self.list_interrupted_runs(conversation_id)?,
            conversation,
            nodes,
            active_path,
            budget,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_message_branch(
        &self,
        conversation_id: &str,
        parent_id: Option<String>,
        role: MessageRole,
        model: Option<String>,
        content: String,
        reasoning: Option<String>,
        attachments: Vec<Attachment>,
        token_usage: Option<TokenUsage>,
    ) -> AppResult<MessageNode> {
        let mut n = blank_node(
            Uuid::new_v4().to_string(),
            conversation_id.into(),
            role,
            content,
        );
        (
            n.parent_id,
            n.model,
            n.reasoning,
            n.attachments,
            n.token_usage,
            n.created_at,
        ) = (
            parent_id,
            model,
            reasoning,
            attachments,
            token_usage,
            now_iso(),
        );
        self.insert_message_node(&n)
    }

    pub fn switch_branch(
        &self,
        conversation_id: &str,
        parent_id: &str,
        child_id: &str,
    ) -> AppResult<ConversationTreeView> {
        self.set_active_child(conversation_id, parent_id, child_id)?;
        self.get_tree_view(conversation_id)
    }

    pub fn fork_conversation(
        &self,
        conversation_id: &str,
        from_message_id: Option<&str>,
        live_messages: &dyn Fn() -> Vec<StreamingMessageSnapshot>,
    ) -> AppResult<Conversation> {
        let forked_id = self.in_immediate_tx(|tx| {
            let source = crate::conversations::read_conversation(tx, conversation_id)?;
            let mut source_nodes: HashMap<String, MessageNode> =
                read_conversation_nodes(tx, conversation_id)?
                    .into_iter()
                    .map(|n| (n.id.clone(), n))
                    .collect();

            let target_id = match from_message_id {
                Some(id) => Some(id.to_owned()),
                None => match crate::undo::history_head(tx, conversation_id)? {
                    Some(head) => head,
                    None => {
                        reconstruct_active_path(source.root_message_id.as_deref(), &source_nodes)
                            .last()
                            .map(|n| n.id.clone())
                    }
                },
            };
            if target_id
                .as_ref()
                .is_some_and(|id| !source_nodes.contains_key(id))
            {
                return Err(AppError::NotFound(format!(
                    "Message {target_id:?} not found in conversation {conversation_id}"
                )));
            }
            for live in live_messages() {
                if let Some(node) = source_nodes.get_mut(&live.message_id) {
                    if node.content != live.content || node.reasoning != live.reasoning {
                        node.content = live.content;
                        node.reasoning = live.reasoning;
                        node.token_count = estimate_message_tokens(node)
                            .saturating_add(run_items_tokens(tx, &node.id)?);
                    }
                    node.reasoning_duration_ms = live.reasoning_duration_ms;
                    node.token_usage = live.token_usage;
                }
            }

            let (mut chain_rev, mut visited, mut cursor) =
                (Vec::new(), HashSet::new(), target_id.clone());
            while let Some(id) = cursor {
                if !visited.insert(id.clone()) {
                    return Err(AppError::Internal(
                        "Detected cycle while forking conversation tree".into(),
                    ));
                }
                let node = source_nodes.get(&id).ok_or_else(|| {
                    AppError::Storage(format!("Broken parent chain at message {id}"))
                })?;
                cursor = node.parent_id.clone();
                chain_rev.push(node.clone());
            }
            chain_rev.reverse();

            let mut forked = crate::conversations::blank_conversation(
                format!(
                    "{} (Fork)",
                    source.title.chars().take(493).collect::<String>()
                ),
                source.active_model.clone(),
                source.permission_mode,
                source.reasoning_effort,
                now_iso(),
            );
            forked.parent_conversation_id = Some(source.id.clone());
            forked.fork_message_id = target_id;
            forked.workspace_owner_id =
                Some(source.workspace_owner_id.clone().unwrap_or(source.id));
            (forked.tags, forked.worktree_path, forked.worktree_branch) =
                (source.tags, source.worktree_path, source.worktree_branch);
            crate::conversations::insert_conversation(tx, &forked)?;

            let mut prev_new_id: Option<String> = None;
            for orig in chain_rev {
                let new_id = Uuid::new_v4().to_string();
                insert_message_node(
                    tx,
                    &MessageNode {
                        id: new_id.clone(),
                        conversation_id: forked.id.clone(),
                        parent_id: prev_new_id.clone(),
                        children_ids: Vec::new(),
                        active_child_id: None,
                        ..orig
                    },
                )?;
                copy_run_items(tx, &orig.id, &new_id)?;
                prev_new_id = Some(new_id);
            }
            tx.execute(
                "UPDATE conversations SET context_end_message_id = ?2 WHERE id = ?1",
                params![forked.id, prev_new_id],
            )
            .db()?;
            Ok(forked.id)
        })?;
        self.get_conversation(&forked_id)
    }

    pub fn set_message_muted_and_budget(
        &self,
        conversation_id: &str,
        message_id: &str,
        muted: bool,
    ) -> AppResult<TokenBudget> {
        self.set_message_muted(conversation_id, message_id, muted)?;
        self.get_token_budget(conversation_id)
    }

    pub fn get_token_budget(&self, conversation_id: &str) -> AppResult<TokenBudget> {
        let conversation = self.get_conversation(conversation_id)?;
        let active_path = self.get_active_path_nodes(conversation_id)?;
        self.compute_budget_for(&conversation, &active_path)
    }

    fn compute_budget_for(
        &self,
        conversation: &Conversation,
        active_path: &[MessageNode],
    ) -> AppResult<TokenBudget> {
        let config = self.get_config()?;
        let preset_prompt = match conversation.skill_id.as_deref() {
            Some(pid) => self.get_skill(pid)?.map(|p| p.system_prompt),
            None => None,
        };
        let (context_window, window_is_estimated) =
            match kernel::published_context_window(&conversation.active_model) {
                Some(w) => (w, false),
                None => (0, true),
            };
        let segments = self.list_compaction_segments(&conversation.id)?;
        let reported = self.reported_context(&conversation.id)?;
        let mut budget = effective_context(active_path, &segments).budget(BudgetLayers {
            system_protocol_tokens: 0,
            global_rules_tokens: estimate_tokens(&config.global_user_rules),
            skill_tokens: preset_prompt.as_deref().map_or(0, estimate_tokens),
            stored_outputs_count: self.count_stored_outputs_for_conversation(&conversation.id)?,
            context_window,
            window_is_estimated,
            reported: &reported,
        });
        budget.last_request_cache = self.last_request_cache(&conversation.id)?;
        Ok(budget)
    }
}

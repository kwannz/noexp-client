//! 职责：实现对话消息树视图聚合（`get_tree_view`）、分支追加/切换、防环对话分叉（`fork_conversation`）与分层上下文 Token 预算计算。
//! 边界与依赖：位于 `crates/store`，直接挂载于 `SqliteStore`，复用 `crate::repo`、`crate::conversations`、`crate::messages` 与 `kernel` 上下文预算引擎。
//! 核心不变量/约束：对话分叉在 `Immediate` 事务内原子复制祖先链路与 `run_items` 上下文，并继承共享 `workspace_owner_id`。

use std::collections::{HashMap, HashSet};

use kernel::{
    effective_context, estimate_message_tokens, estimate_tokens, AppError, AppResult, Attachment,
    BrowserControlState, BudgetLayers, Conversation, ConversationTreeView, MessageNode,
    MessageRole, StreamingMessageSnapshot, TokenBudget, TokenUsage,
};
use rusqlite::params;
use uuid::Uuid;

use crate::repo::now_iso;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

impl SqliteStore {
    pub fn get_tree_view(&self, conversation_id: &str) -> AppResult<ConversationTreeView> {
        let conversation = self.get_conversation(conversation_id)?;
        let nodes: HashMap<String, MessageNode> = self
            .get_conversation_nodes(conversation_id)?
            .into_iter()
            .map(|n| (n.id.clone(), n))
            .collect();
        let active_path = reconstruct_active_path(conversation.root_message_id.as_deref(), &nodes);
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

    pub fn get_active_path(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>> {
        self.get_active_path_nodes(conversation_id)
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
        self.insert_message_node(&MessageNode {
            id: Uuid::new_v4().to_string(),
            conversation_id: conversation_id.to_string(),
            parent_id,
            children_ids: Vec::new(),
            active_child_id: None,
            role,
            model,
            bot_id: None,
            content,
            reasoning,
            reasoning_duration_ms: None,
            muted_from_context: false,
            token_count: 0,
            attachments,
            token_usage,
            created_at: now_iso(),
        })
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
                crate::messages::read_conversation_nodes(tx, conversation_id)?
                    .into_iter()
                    .map(|n| (n.id.clone(), n))
                    .collect();

            let target_id = match from_message_id {
                Some(id) => Some(id.to_owned()),
                None => reconstruct_active_path(source.root_message_id.as_deref(), &source_nodes)
                    .last()
                    .map(|n| n.id.clone()),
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
                            .saturating_add(crate::run_items::run_items_tokens(tx, &node.id)?);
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

            let now = now_iso();
            let forked = Conversation {
                id: Uuid::new_v4().to_string(),
                title: format!(
                    "{} (Fork)",
                    source.title.chars().take(493).collect::<String>()
                ),
                parent_conversation_id: Some(source.id.clone()),
                fork_message_id: target_id,
                context_end_message_id: None,
                workspace_owner_id: Some(
                    source
                        .workspace_owner_id
                        .clone()
                        .unwrap_or_else(|| source.id.clone()),
                ),
                workspace_root: None,
                root_message_id: None,
                skill_id: None,
                browser_profile_id: None,
                browser_space_id: None,
                ssh_profile_id: None,
                browser_control_state: BrowserControlState::Idle,
                created_at: now.clone(),
                updated_at: now,
                ..source
            };
            crate::conversations::insert_conversation(tx, &forked)?;

            let mut prev_new_id: Option<String> = None;
            for orig in chain_rev {
                let new_id = Uuid::new_v4().to_string();
                crate::messages::insert_message_node(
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
                crate::run_items::copy_run_items(tx, &orig.id, &new_id)?;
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
                Some(window) => (window, false),
                None => (0, true),
            };
        let stored_outputs_count = self.count_stored_outputs_for_conversation(&conversation.id)?;
        let segments = self.list_compaction_segments(&conversation.id)?;
        let reported = self.reported_context(&conversation.id)?;
        let mut budget = effective_context(active_path, &segments).budget(BudgetLayers {
            system_protocol_tokens: 0,
            global_rules_tokens: estimate_tokens(&config.global_user_rules),
            skill_tokens: preset_prompt.as_deref().map_or(0, estimate_tokens),
            stored_outputs_count,
            context_window,
            window_is_estimated,
            reported: &reported,
        });
        budget.last_request_cache = self.last_request_cache(&conversation.id)?;
        Ok(budget)
    }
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

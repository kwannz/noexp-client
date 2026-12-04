use std::collections::{HashMap, HashSet};

use chrono::Utc;
use uuid::Uuid;

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{
    effective_context, estimate_message_tokens, estimate_tokens, Attachment, BudgetLayers,
    Conversation, ConversationTreeView, MessageNode, MessageRole, TokenBudget, TokenUsage,
};
use kernel::{AppError, AppResult};

impl SqliteStore {
    pub fn get_tree_view(&self, conversation_id: &str) -> AppResult<ConversationTreeView> {
        TreeEngine::new(self.clone()).get_tree_view(conversation_id)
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
        TreeEngine::new(self.clone()).add_message_branch(
            conversation_id,
            parent_id,
            role,
            model,
            content,
            reasoning,
            attachments,
            token_usage,
        )
    }

    pub fn fork_conversation(
        &self,
        conversation_id: &str,
        from_message_id: Option<&str>,
        live_messages: &dyn Fn() -> Vec<kernel::StreamingMessageSnapshot>,
    ) -> AppResult<Conversation> {
        TreeEngine::new(self.clone()).fork_conversation(
            conversation_id,
            from_message_id,
            live_messages,
        )
    }

    pub fn get_token_budget(&self, conversation_id: &str) -> AppResult<TokenBudget> {
        TreeEngine::new(self.clone()).get_token_budget(conversation_id)
    }

    pub fn switch_branch(
        &self,
        conversation_id: &str,
        parent_id: &str,
        child_id: &str,
    ) -> AppResult<ConversationTreeView> {
        TreeEngine::new(self.clone()).switch_branch(conversation_id, parent_id, child_id)
    }

    pub fn set_message_muted_and_budget(
        &self,
        conversation_id: &str,
        message_id: &str,
        muted: bool,
    ) -> AppResult<TokenBudget> {
        TreeEngine::new(self.clone()).set_message_muted(conversation_id, message_id, muted)
    }
}

#[derive(Clone)]
pub struct TreeEngine {
    store: SqliteStore,
}

impl TreeEngine {
    pub fn new(store: SqliteStore) -> Self {
        Self { store }
    }

    pub fn store(&self) -> &SqliteStore {
        &self.store
    }

    pub fn get_tree_view(&self, conversation_id: &str) -> AppResult<ConversationTreeView> {
        let conversation = self.store.get_conversation(conversation_id)?;
        let all_nodes = self.store.get_conversation_nodes(conversation_id)?;
        let nodes: HashMap<String, MessageNode> = all_nodes
            .into_iter()
            .map(|node| (node.id.clone(), node))
            .collect();

        let active_path = reconstruct_active_path(conversation.root_message_id.as_deref(), &nodes);
        let budget = self.compute_budget_for(&conversation, &active_path)?;
        let interrupted_runs = self.store.list_interrupted_runs(conversation_id)?;

        Ok(ConversationTreeView {
            draft: self.store.conversation_draft(conversation_id)?,
            conversation,
            nodes,
            active_path,
            budget,
            interrupted_runs,
        })
    }

    pub fn get_active_path(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>> {
        self.store.get_active_path_nodes(conversation_id)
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
        let node = MessageNode {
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
            created_at: Utc::now().to_rfc3339(),
        };
        self.store.insert_message_node(&node)
    }

    pub fn switch_branch(
        &self,
        conversation_id: &str,
        parent_id: &str,
        child_id: &str,
    ) -> AppResult<ConversationTreeView> {
        self.store
            .set_active_child(conversation_id, parent_id, child_id)?;
        self.get_tree_view(conversation_id)
    }

    pub fn fork_conversation(
        &self,
        conversation_id: &str,
        from_message_id: Option<&str>,
        live_messages: &dyn Fn() -> Vec<kernel::StreamingMessageSnapshot>,
    ) -> AppResult<Conversation> {
        let mut conn = self.store.lock_conn()?;
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .db()?;
        let source = crate::conversations::read_conversation(&tx, conversation_id)?;
        let mut source_nodes: HashMap<String, MessageNode> =
            crate::messages::read_conversation_nodes(&tx, conversation_id)?
                .into_iter()
                .map(|node| (node.id.clone(), node))
                .collect();

        let from_message_id = match from_message_id {
            Some(id) => Some(id.to_owned()),
            None => reconstruct_active_path(source.root_message_id.as_deref(), &source_nodes)
                .last()
                .map(|node| node.id.clone()),
        };
        if from_message_id
            .as_ref()
            .is_some_and(|id| !source_nodes.contains_key(id))
        {
            return Err(AppError::NotFound(format!(
                "Message {from_message_id:?} not found in conversation {conversation_id}"
            )));
        }

        for live in live_messages() {
            if let Some(node) = source_nodes.get_mut(&live.message_id) {
                if node.content != live.content || node.reasoning != live.reasoning {
                    node.content = live.content;
                    node.reasoning = live.reasoning;
                    node.token_count = estimate_message_tokens(node)
                        .saturating_add(crate::run_items::run_items_tokens(&tx, &node.id)?);
                }
                node.reasoning_duration_ms = live.reasoning_duration_ms;
                node.token_usage = live.token_usage;
            }
        }

        // Walk upward from target to root with cycle protection.
        let mut chain_rev = Vec::new();
        let mut visited = HashSet::new();
        let mut cursor = from_message_id.clone();
        while let Some(id) = cursor {
            if !visited.insert(id.clone()) {
                return Err(AppError::Internal(
                    "Detected cycle while forking conversation tree".to_string(),
                ));
            }
            let node = source_nodes
                .get(&id)
                .ok_or_else(|| AppError::Storage(format!("Broken parent chain at message {id}")))?;
            chain_rev.push(node.clone());
            cursor = node.parent_id.clone();
        }
        chain_rev.reverse();

        let mut forked = source.clone();
        forked.id = Uuid::new_v4().to_string();
        forked.title = format!(
            "{} (Fork)",
            source.title.chars().take(493).collect::<String>()
        );
        forked.parent_conversation_id = Some(source.id.clone());
        forked.fork_message_id = from_message_id;
        forked.context_end_message_id = None;
        forked.workspace_owner_id = Some(match &source.workspace_owner_id {
            Some(owner) => owner.clone(),
            None => source.id.clone(),
        });
        forked.workspace_root = None;
        forked.root_message_id = None;
        forked.skill_id = None;
        forked.browser_profile_id = None;
        forked.browser_space_id = None;
        forked.ssh_profile_id = None;
        forked.browser_control_state = kernel::BrowserControlState::Idle;
        forked.created_at = Utc::now().to_rfc3339();
        forked.updated_at = forked.created_at.clone();
        crate::conversations::insert_conversation(&tx, &forked)?;

        let mut prev_new_id: Option<String> = None;
        for original in chain_rev {
            let new_id = Uuid::new_v4().to_string();
            let cloned = MessageNode {
                id: new_id.clone(),
                conversation_id: forked.id.clone(),
                parent_id: prev_new_id.clone(),
                children_ids: Vec::new(),
                active_child_id: None,
                role: original.role,
                model: original.model,
                bot_id: original.bot_id,
                content: original.content,
                reasoning: original.reasoning,
                reasoning_duration_ms: original.reasoning_duration_ms,
                muted_from_context: original.muted_from_context,
                token_count: original.token_count,
                attachments: original.attachments,
                token_usage: original.token_usage,
                created_at: original.created_at,
            };
            crate::messages::insert_message_node(&tx, &cloned)?;
            // The fork continues with the same tool context (CTX-ITEMS-01).
            crate::run_items::copy_run_items(&tx, &original.id, &new_id)?;
            prev_new_id = Some(new_id);
        }

        tx.execute(
            "UPDATE conversations SET context_end_message_id = ?2 WHERE id = ?1",
            rusqlite::params![forked.id, prev_new_id],
        )
        .db()?;
        tx.commit().db()?;
        drop(conn);
        self.store.get_conversation(&forked.id)
    }

    pub fn set_message_muted(
        &self,
        conversation_id: &str,
        message_id: &str,
        muted: bool,
    ) -> AppResult<TokenBudget> {
        self.store
            .set_message_muted(conversation_id, message_id, muted)?;
        self.get_token_budget(conversation_id)
    }

    pub fn get_token_budget(&self, conversation_id: &str) -> AppResult<TokenBudget> {
        let conversation = self.store.get_conversation(conversation_id)?;
        let active_path = self.store.get_active_path_nodes(conversation_id)?;
        self.compute_budget_for(&conversation, &active_path)
    }

    /// Budget from persisted state only. The system prompt is compiled by `core` per turn
    /// (mode, runtime, workspace), so it cannot be known here: `system_protocol_tokens` is 0,
    /// meaning "not measured", and the total excludes it. Run budgets carry the compiled figure.
    fn compute_budget_for(
        &self,
        conversation: &Conversation,
        active_path: &[MessageNode],
    ) -> AppResult<TokenBudget> {
        let config = self.store.get_config()?;
        let preset_prompt = match conversation.skill_id.as_deref() {
            Some(pid) => self.store.get_skill(pid)?.map(|p| p.system_prompt),
            None => None,
        };
        // The published window of the conversation's model; 0 marks it unknown, never a guess.
        let (context_window, window_is_estimated) =
            match kernel::published_context_window(&conversation.active_model) {
                Some(window) => (window, false),
                None => (0, true),
            };
        let stored_outputs_count = self
            .store
            .count_stored_outputs_for_conversation(&conversation.id)?;
        let segments = self.store.list_compaction_segments(&conversation.id)?;
        let reported = self.store.reported_context(&conversation.id)?;
        let mut budget = effective_context(active_path, &segments).budget(BudgetLayers {
            system_protocol_tokens: 0,
            global_rules_tokens: estimate_tokens(&config.global_user_rules),
            skill_tokens: preset_prompt.as_deref().map_or(0, estimate_tokens),
            stored_outputs_count,
            context_window,
            window_is_estimated,
            reported: &reported,
        });
        budget.last_request_cache = self.store.last_request_cache(&conversation.id)?;
        Ok(budget)
    }
}

fn reconstruct_active_path(
    root_message_id: Option<&str>,
    nodes: &HashMap<String, MessageNode>,
) -> Vec<MessageNode> {
    let mut path = Vec::new();
    let mut visited = HashSet::new();
    let mut current_id = root_message_id.map(ToString::to_string);

    while let Some(id) = current_id {
        if !visited.insert(id.clone()) {
            break;
        }
        let Some(node) = nodes.get(&id) else {
            break;
        };
        path.push(node.clone());

        current_id = node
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
    }

    path
}

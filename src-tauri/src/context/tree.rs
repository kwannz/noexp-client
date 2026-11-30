use std::collections::{HashMap, HashSet};

use chrono::Utc;
use uuid::Uuid;

use crate::context::rag::build_structured_rolling_summary;
use crate::error::{AppError, AppResult};
use crate::models::{
    find_model, Attachment, Conversation, ConversationTreeView, MessageNode, MessageRole,
    TokenBudget, TokenUsage, DEFAULT_CONTEXT_WINDOW, DEFAULT_SYSTEM_PROTOCOL,
};
use crate::storage::SqliteStore;

const MESSAGE_FRAMING_TOKENS: u32 = 4;
const IMAGE_ATTACHMENT_TOKENS: u32 = 256;
const FILE_ATTACHMENT_BASE_TOKENS: u32 = 64;
const COMPACT_KEEP_RECENT_TURNS: usize = 4;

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

        Ok(ConversationTreeView {
            conversation,
            nodes,
            active_path,
            budget,
        })
    }

    pub fn get_active_path(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>> {
        let view = self.get_tree_view(conversation_id)?;
        Ok(view.active_path)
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
            content,
            reasoning,
            reasoning_duration_ms: None,
            muted_from_context: false,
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
        from_message_id: &str,
    ) -> AppResult<Conversation> {
        let source = self.store.get_conversation(conversation_id)?;
        let source_nodes: HashMap<String, MessageNode> = self
            .store
            .get_conversation_nodes(conversation_id)?
            .into_iter()
            .map(|node| (node.id.clone(), node))
            .collect();

        if !source_nodes.contains_key(from_message_id) {
            return Err(AppError::NotFound(format!(
                "Message {from_message_id} not found in conversation {conversation_id}"
            )));
        }

        // Walk upward from target to root with cycle protection.
        let mut chain_rev = Vec::new();
        let mut visited = HashSet::new();
        let mut cursor = Some(from_message_id.to_string());
        while let Some(id) = cursor {
            if !visited.insert(id.clone()) {
                return Err(AppError::Internal(
                    "Detected cycle while forking conversation tree".to_string(),
                ));
            }
            let node = source_nodes.get(&id).ok_or_else(|| {
                AppError::Storage(format!("Broken parent chain at message {id}"))
            })?;
            chain_rev.push(node.clone());
            cursor = node.parent_id.clone();
        }
        chain_rev.reverse();

        let fork_title = format!("{} (Fork)", source.title);
        let forked = self.store.create_conversation(
            Some(fork_title),
            Some(source.active_model.clone()),
            source.preset_id.clone(),
        )?;

        if source.rolling_summary.is_some() {
            let _ = self.store.update_conversation_meta(
                &forked.id,
                None,
                None,
                None,
                Some(source.rolling_summary.as_deref()),
            )?;
        }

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
                content: original.content,
                reasoning: original.reasoning,
                reasoning_duration_ms: original.reasoning_duration_ms,
                muted_from_context: original.muted_from_context,
                attachments: original.attachments,
                token_usage: original.token_usage,
                created_at: original.created_at,
            };
            self.store.insert_message_node(&cloned)?;
            prev_new_id = Some(new_id);
        }

        self.store.get_conversation(&forked.id)
    }

    pub fn set_message_muted(
        &self,
        conversation_id: &str,
        message_id: &str,
        muted: bool,
    ) -> AppResult<TokenBudget> {
        let _ = self
            .store
            .set_message_muted(conversation_id, message_id, muted)?;
        self.get_token_budget(conversation_id)
    }

    /// Compacts older non-muted turns on the active path into a 4-section structured
    /// `rolling_summary` and marks compacted turns as `muted_from_context = true` so
    /// active context stays bounded while full conversation history remains visible.
    pub fn compact_conversation(&self, conversation_id: &str) -> AppResult<ConversationTreeView> {
        let view = self.get_tree_view(conversation_id)?;
        let active_unmuted: Vec<MessageNode> = view
            .active_path
            .iter()
            .filter(|node| !node.muted_from_context)
            .cloned()
            .collect();

        if active_unmuted.is_empty() {
            return Ok(view);
        }

        let keep_tail = if active_unmuted.len() > COMPACT_KEEP_RECENT_TURNS {
            COMPACT_KEEP_RECENT_TURNS
        } else if active_unmuted.len() > 2 {
            2
        } else {
            active_unmuted.len()
        };

        let compact_count = active_unmuted.len().saturating_sub(keep_tail);
        let overflow_slice: &[MessageNode] = if compact_count > 0 {
            &active_unmuted[..compact_count]
        } else {
            &active_unmuted[..]
        };

        let goal = active_unmuted
            .iter()
            .find(|n| n.role == MessageRole::User && !n.content.trim().is_empty())
            .map(|n| n.content.as_str())
            .unwrap_or(&view.conversation.title);

        let summary = build_structured_rolling_summary(
            goal,
            view.conversation.rolling_summary.as_deref(),
            overflow_slice,
        );

        let _ = self
            .store
            .update_conversation_rolling_summary(conversation_id, Some(&summary))?;

        if compact_count > 0 {
            for node in &active_unmuted[..compact_count] {
                let _ = self
                    .store
                    .set_message_muted(conversation_id, &node.id, true)?;
            }
        }

        self.get_tree_view(conversation_id)
    }

    pub fn get_token_budget(&self, conversation_id: &str) -> AppResult<TokenBudget> {
        let view = self.get_tree_view(conversation_id)?;
        Ok(view.budget)
    }

    fn compute_budget_for(
        &self,
        conversation: &Conversation,
        active_path: &[MessageNode],
    ) -> AppResult<TokenBudget> {
        let config = self.store.get_config()?;
        let preset_prompt = match conversation.preset_id.as_deref() {
            Some(pid) => self.store.get_preset(pid)?.map(|p| p.system_prompt),
            None => None,
        };
        let context_window = find_model(&conversation.active_model)
            .map(|m| m.context_window)
            .unwrap_or(DEFAULT_CONTEXT_WINDOW);
        let offloaded_refs_count = self.store.count_offloaded_refs().unwrap_or(0);

        Ok(calculate_token_budget_with_extras(
            DEFAULT_SYSTEM_PROTOCOL,
            &config.global_user_rules,
            preset_prompt.as_deref(),
            conversation.rolling_summary.as_deref(),
            active_path,
            context_window,
            0,
            offloaded_refs_count,
        ))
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

/// Estimates token count accurately across ASCII/Latin and CJK/Unicode text.
/// ASCII characters average ~4 chars/token; CJK and multi-byte ideographs average ~1 token/char.
pub fn estimate_tokens(text: &str) -> u32 {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return 0;
    }

    let mut ascii_chars: usize = 0;
    let mut non_ascii_chars: usize = 0;
    for ch in trimmed.chars() {
        if ch.is_ascii() {
            ascii_chars += 1;
        } else {
            non_ascii_chars += 1;
        }
    }

    let ascii_tokens = (ascii_chars as f64 / 4.0).ceil() as u32;
    let non_ascii_tokens = non_ascii_chars as u32;
    (ascii_tokens + non_ascii_tokens).max(1)
}

pub fn estimate_message_tokens(node: &MessageNode) -> u32 {
    let content_tokens = estimate_tokens(&node.content);
    let attachment_tokens: u32 = node
        .attachments
        .iter()
        .map(|att| {
            if att.kind == "image" {
                IMAGE_ATTACHMENT_TOKENS
            } else {
                FILE_ATTACHMENT_BASE_TOKENS + estimate_tokens(&att.name)
            }
        })
        .sum();
    MESSAGE_FRAMING_TOKENS + content_tokens + attachment_tokens
}

pub fn calculate_token_budget(
    system_protocol: &str,
    global_user_rules: &str,
    preset_prompt: Option<&str>,
    rolling_summary: Option<&str>,
    active_path: &[MessageNode],
    context_window: u32,
) -> TokenBudget {
    calculate_token_budget_with_extras(
        system_protocol,
        global_user_rules,
        preset_prompt,
        rolling_summary,
        active_path,
        context_window,
        0,
        0,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn calculate_token_budget_with_extras(
    system_protocol: &str,
    global_user_rules: &str,
    preset_prompt: Option<&str>,
    rolling_summary: Option<&str>,
    active_path: &[MessageNode],
    context_window: u32,
    rag_tokens: usize,
    offloaded_refs_count: usize,
) -> TokenBudget {
    let system_protocol_tokens = estimate_tokens(system_protocol);
    let global_rules_tokens = estimate_tokens(global_user_rules);
    let preset_tokens = preset_prompt.map(estimate_tokens).unwrap_or(0);
    let summary_tokens = rolling_summary.map(estimate_tokens).unwrap_or(0);

    let mut history_tokens: u32 = 0;
    let mut muted_saved_tokens: u32 = 0;

    for node in active_path {
        let msg_tokens = estimate_message_tokens(node);
        if node.muted_from_context {
            muted_saved_tokens = muted_saved_tokens.saturating_add(msg_tokens);
        } else {
            history_tokens = history_tokens.saturating_add(msg_tokens);
        }
    }

    let rag_tokens_u32 = u32::try_from(rag_tokens).unwrap_or(u32::MAX);
    let total_context_tokens = system_protocol_tokens
        .saturating_add(global_rules_tokens)
        .saturating_add(preset_tokens)
        .saturating_add(summary_tokens)
        .saturating_add(history_tokens)
        .saturating_add(rag_tokens_u32);

    let utilization_pct = if context_window > 0 {
        let raw = (total_context_tokens as f64 / context_window as f64) * 100.0;
        (raw * 100.0).round() / 100.0
    } else {
        0.0
    };

    TokenBudget {
        system_protocol_tokens,
        global_rules_tokens,
        preset_tokens,
        history_tokens,
        muted_saved_tokens,
        summary_tokens,
        rag_tokens,
        offloaded_refs_count,
        total_context_tokens,
        context_window,
        utilization_pct,
    }
}

use std::collections::{HashMap, HashSet};

use chrono::Utc;
use uuid::Uuid;

use kernel::{AppError, AppResult};
use kernel::{
    estimate_message_tokens, estimate_tokens, known_model_context_window, Attachment,
    CompactionLevel, CompactionSegment, Conversation, ConversationTreeView, MessageNode,
    MessageRole, TokenBudget, TokenUsage, DEFAULT_SYSTEM_PROTOCOL,
};
use crate::sqlite::SqliteStore;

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
            source.skill_id.clone(),
        )?;

        if source.rolling_summary.is_some() {
            self.store.update_conversation_meta(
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
                token_count: original.token_count,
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
        self.store
            .set_message_muted(conversation_id, message_id, muted)?;
        self.get_token_budget(conversation_id)
    }

    pub fn get_token_budget(&self, conversation_id: &str) -> AppResult<TokenBudget> {
        let conversation = self.store.get_conversation(conversation_id)?;
        let active_path = self.store.get_active_path_nodes(conversation_id)?;
        self.compute_budget_for(&conversation, &active_path)
    }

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
        let context_window = known_model_context_window(&conversation.active_model);
        let window_is_estimated = !is_known_curated_model(&conversation.active_model);
        let stored_outputs_count = self
            .store
            .count_stored_outputs_for_conversation(&conversation.id)?;
        let segments = self.store.list_compaction_segments(&conversation.id)?;
        let active_segments: Vec<CompactionSegment> =
            segments.into_iter().filter(|s| !s.restored).collect();
        let calibration_factor = self
            .store
            .get_model_calibration(&conversation.active_model)?
            .map(|c| c.factor)
            .unwrap_or(1.0);

        let summarized_ids = collect_summarized_message_ids(active_path, &active_segments);
        let effective_path: Vec<MessageNode> = active_path
            .iter()
            .filter(|node| !summarized_ids.contains(&node.id))
            .cloned()
            .collect();

        let system_protocol_tokens = estimate_tokens(DEFAULT_SYSTEM_PROTOCOL);
        let global_rules_tokens = estimate_tokens(&config.global_user_rules);
        let skill_tokens = preset_prompt.as_deref().map_or(0, estimate_tokens);
        let mut summary_tokens = conversation
            .rolling_summary
            .as_deref()
            .map(estimate_tokens)
            .unwrap_or(0);
        let mut history_tokens: u32 = 0;
        let mut muted_saved_tokens: u32 = 0;
        for node in &effective_path {
            let msg_tokens = if node.token_count > 0 {
                node.token_count
            } else {
                estimate_message_tokens(node)
            };
            if node.muted_from_context {
                muted_saved_tokens = muted_saved_tokens.saturating_add(msg_tokens);
            } else {
                history_tokens = history_tokens.saturating_add(msg_tokens);
            }
        }

        let mut summary_segment_tokens: u32 = 0;
        let mut trim_saved_tokens: u32 = 0;
        let mut compacted_saved_tokens: u32 = 0;
        for seg in &active_segments {
            compacted_saved_tokens = compacted_saved_tokens.saturating_add(seg.saved_tokens);
            match seg.level {
                CompactionLevel::ToolOutputTrim => {
                    trim_saved_tokens = trim_saved_tokens.saturating_add(seg.saved_tokens);
                }
                CompactionLevel::SegmentSummary | CompactionLevel::DeepSummary => {
                    summary_segment_tokens =
                        summary_segment_tokens.saturating_add(seg.compacted_tokens);
                }
            }
        }

        history_tokens = history_tokens.saturating_sub(trim_saved_tokens);
        summary_tokens = summary_tokens.saturating_add(summary_segment_tokens);

        let raw_total = system_protocol_tokens
            .saturating_add(global_rules_tokens)
            .saturating_add(skill_tokens)
            .saturating_add(summary_tokens)
            .saturating_add(history_tokens);
        let calibrated_total = if (calibration_factor - 1.0).abs() > 0.005 {
            ((raw_total as f64) * calibration_factor).round().max(0.0) as u32
        } else {
            raw_total
        };
        let utilization_pct = if context_window > 0 {
            let pct = (calibrated_total as f64 / context_window as f64) * 100.0;
            (pct * 100.0).round() / 100.0
        } else {
            0.0
        };
        Ok(TokenBudget {
            system_protocol_tokens,
            global_rules_tokens,
            skill_tokens,
            history_tokens,
            muted_saved_tokens,
            compacted_saved_tokens,
            active_compactions_count: active_segments.len() as u32,
            summary_tokens,
            rag_tokens: 0,
            stored_outputs_count,
            total_context_tokens: calibrated_total,
            context_window,
            utilization_pct,
            calibration_factor,
            window_is_estimated,
        })
    }
}

fn is_known_curated_model(model_id: &str) -> bool {
    matches!(
        model_id,
        "claude-sonnet-4" | "o3-mini" | "gpt-4.1" | "deepseek-r1" | "gemini-2.5-pro"
    )
}

fn collect_summarized_message_ids(
    active_path: &[MessageNode],
    active_segments: &[CompactionSegment],
) -> HashSet<String> {
    let mut covered = HashSet::new();
    if active_segments.is_empty() || active_path.is_empty() {
        return covered;
    }
    let idx_by_id: HashMap<&str, usize> = active_path
        .iter()
        .enumerate()
        .map(|(idx, node)| (node.id.as_str(), idx))
        .collect();
    for seg in active_segments {
        if matches!(seg.level, CompactionLevel::ToolOutputTrim) {
            continue;
        }
        let Some(&start_idx) = idx_by_id.get(seg.start_message_id.as_str()) else {
            continue;
        };
        let Some(&end_idx) = idx_by_id.get(seg.end_message_id.as_str()) else {
            continue;
        };
        let (lo, hi) = if start_idx <= end_idx {
            (start_idx, end_idx)
        } else {
            (end_idx, start_idx)
        };
        for node in &active_path[lo..=hi] {
            covered.insert(node.id.clone());
        }
    }
    covered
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


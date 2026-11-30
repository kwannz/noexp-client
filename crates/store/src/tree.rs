use std::collections::{HashMap, HashSet};

use chrono::Utc;
use uuid::Uuid;

use kernel::{AppError, AppResult};
use kernel::{
    calculate_token_budget_with_extras, known_model_context_window, Attachment, CompactionLevel,
    CompactionSegment, Conversation, ConversationTreeView, MessageNode, MessageRole, TokenBudget,
    TokenUsage, DEFAULT_SYSTEM_PROTOCOL,
};
use crate::sqlite::SqliteStore;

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
            source.preset_id.clone(),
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

        self.store
            .update_conversation_rolling_summary(conversation_id, Some(&summary))?;

        if compact_count > 0 {
            for node in &active_unmuted[..compact_count] {
                self.store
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
        let context_window = known_model_context_window(&conversation.active_model);
        let window_is_estimated = !is_known_curated_model(&conversation.active_model);
        let offloaded_refs_count = self.store.count_offloaded_refs()?;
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

        let mut budget = calculate_token_budget_with_extras(
            DEFAULT_SYSTEM_PROTOCOL,
            &config.global_user_rules,
            preset_prompt.as_deref(),
            conversation.rolling_summary.as_deref(),
            &effective_path,
            context_window,
            0,
            offloaded_refs_count,
        );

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

        budget.history_tokens = budget.history_tokens.saturating_sub(trim_saved_tokens);
        budget.summary_tokens = budget.summary_tokens.saturating_add(summary_segment_tokens);
        budget.compacted_saved_tokens = compacted_saved_tokens;
        budget.active_compactions_count = active_segments.len() as u32;
        budget.calibration_factor = calibration_factor;
        budget.window_is_estimated = window_is_estimated;

        let raw_total = budget
            .system_protocol_tokens
            .saturating_add(budget.global_rules_tokens)
            .saturating_add(budget.preset_tokens)
            .saturating_add(budget.summary_tokens)
            .saturating_add(budget.history_tokens)
            .saturating_add(u32::try_from(budget.rag_tokens).unwrap_or(u32::MAX));
        let calibrated_total = if (calibration_factor - 1.0).abs() > 0.005 {
            ((raw_total as f64) * calibration_factor).round().max(0.0) as u32
        } else {
            raw_total
        };
        budget.total_context_tokens = calibrated_total;
        budget.utilization_pct = if context_window > 0 {
            let pct = (calibrated_total as f64 / context_window as f64) * 100.0;
            (pct * 100.0).round() / 100.0
        } else {
            0.0
        };
        Ok(budget)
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

fn clip_chars(text: &str, max_chars: usize) -> String {
    let normalized = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let count = normalized.chars().count();
    if count <= max_chars {
        normalized
    } else {
        let clipped: String = normalized.chars().take(max_chars.saturating_sub(3)).collect();
        format!("{clipped}...")
    }
}

/// Builds a compact, deterministic 4-section structured rolling summary anchored around:
/// 1. Goal & Constraints
/// 2. Confirmed Facts
/// 3. Key State / Refs
/// 4. Open Questions
pub fn build_structured_rolling_summary(
    goal: &str,
    previous_summary: Option<&str>,
    overflow: &[MessageNode],
) -> String {
    let derived_goal = if !goal.trim().is_empty() {
        clip_chars(goal, 260)
    } else {
        overflow
            .iter()
            .find(|m| m.role == MessageRole::User && !m.content.trim().is_empty())
            .map(|m| clip_chars(&m.content, 260))
            .unwrap_or_else(|| "Ongoing noexp session.".to_string())
    };

    let mut confirmed_facts: Vec<String> = Vec::new();
    let mut key_refs: Vec<String> = Vec::new();
    let mut open_questions: Vec<String> = Vec::new();

    if let Some(prev) = previous_summary.map(str::trim).filter(|s| !s.is_empty()) {
        let mut section = "";
        for raw_line in prev.lines() {
            let line = raw_line.trim();
            if line.starts_with("## ") {
                section = line;
                continue;
            }
            let item = line.strip_prefix("- ").unwrap_or(line).trim();
            if item.is_empty() || item.eq_ignore_ascii_case("None recorded.") {
                continue;
            }
            match section {
                "## Confirmed Facts" if confirmed_facts.len() < 4 => {
                    confirmed_facts.push(clip_chars(item, 180));
                }
                "## Key State / Refs" if key_refs.len() < 4 => {
                    key_refs.push(clip_chars(item, 180));
                }
                "## Open Questions" if open_questions.len() < 3 => {
                    open_questions.push(clip_chars(item, 180));
                }
                _ => {}
            }
        }
    }

    for node in overflow {
        let trimmed = node.content.trim();
        if trimmed.is_empty() && node.attachments.is_empty() {
            continue;
        }

        // Capture attachment / ref / URL pointers into Key State / Refs.
        for att in &node.attachments {
            if key_refs.len() < 8 {
                key_refs.push(format!("Attachment ({}): {}", att.kind, att.name));
            }
        }
        for line in trimmed.lines() {
            let clean = line.trim();
            if (clean.contains("fetch_ref(")
                || clean.contains("ref_")
                || clean.contains("http://")
                || clean.contains("https://"))
                && key_refs.len() < 8
            {
                key_refs.push(clip_chars(clean, 160));
            }
        }

        match node.role {
            MessageRole::Assistant | MessageRole::Tool => {
                if confirmed_facts.len() < 8 && !trimmed.is_empty() {
                    let prefix = match node.model.as_deref() {
                        Some(m) => format!("[{m}] "),
                        None => String::new(),
                    };
                    confirmed_facts.push(format!("{prefix}{}", clip_chars(trimmed, 180)));
                }
            }
            MessageRole::User => {
                if (trimmed.contains('?') || trimmed.contains('？')) && open_questions.len() < 5 {
                    open_questions.push(clip_chars(trimmed, 160));
                } else if confirmed_facts.len() < 8 && !trimmed.is_empty() {
                    confirmed_facts.push(format!("[user] {}", clip_chars(trimmed, 160)));
                }
            }
            MessageRole::System => {}
        }
    }

    let format_bullets = |items: &[String]| -> String {
        if items.is_empty() {
            "- None recorded.".to_string()
        } else {
            items
                .iter()
                .map(|item| format!("- {item}"))
                .collect::<Vec<_>>()
                .join("\n")
        }
    };

    format!(
        "## Goal & Constraints\n- {derived_goal}\n\n\
## Confirmed Facts\n{}\n\n\
## Key State / Refs\n{}\n\n\
## Open Questions\n{}",
        format_bullets(&confirmed_facts),
        format_bullets(&key_refs),
        format_bullets(&open_questions),
    )
}


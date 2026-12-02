//! The one effective-context computation (CTX-DUP-01): what of a conversation path the model
//! sees once compaction is applied, and the token budget that follows from it. The prompt
//! compiler, the compactor, the stored budget (`store::tree`) and the run's final budget all
//! read it from here. Its total follows pi's `estimateContextTokens` (CTX-ACCT-01): the
//! gateway usage of the last valid reply plus an estimate of every message after it.
//!
//! Portions ported from pi-mono (https://github.com/badlogic/pi-mono), Copyright (c) 2026 Earendil Inc., MIT License.
//! (From `buildContextEntries` in `packages/coding-agent/src/core/session-manager.ts`: a summary
//! takes the place of the messages it covers and the model sees it, then every kept message.
//! pi keeps only the latest compaction and drops everything before its first kept entry. noexp
//! keeps every segment so each can be restored: a new compaction updates the previous summary
//! into a segment that covers the previous one's range too (CTX-SUM-01), and a segment whose
//! range lies inside another segment in the context is folded into it, so the model sees one
//! summary. Restoring the newer segment brings the folded one back.)

use std::collections::{HashMap, HashSet};

use crate::text::{context_utilization_pct, message_token_count};
use crate::types::{CompactionSegment, MessageNode, MessageRole, TokenBudget};

/// The context size the gateway reported for the request that last wrote `message_id`, made
/// in the conversation's current context epoch (`Store::reported_context`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportedContext {
    pub message_id: String,
    pub tokens: u32,
}

/// One item of the effective context, in the order the model sees it.
#[derive(Debug, Clone, Copy)]
pub enum ContextEntry<'a> {
    /// A compaction summary, standing where its first covered message stood.
    Summary(&'a CompactionSegment),
    /// A message the model sees verbatim: on the path, not muted, not covered by a summary.
    Message(&'a MessageNode),
}

/// The effective context of one path and the figures the budget reads from it.
#[derive(Debug, Clone)]
pub struct EffectiveContext<'a> {
    pub entries: Vec<ContextEntry<'a>>,
    /// Tokens of the messages the model sees verbatim.
    pub history_tokens: u32,
    /// Tokens of muted messages that no summary covers.
    pub muted_saved_tokens: u32,
    /// Tokens of the summaries that stand in the context.
    pub summary_tokens: u32,
    /// Tokens the summaries in the context save.
    pub compacted_saved_tokens: u32,
    /// Summaries in the context.
    pub active_compactions_count: u32,
    /// Unrestored segments on the path whose range lies inside a later summary in the context,
    /// so the model sees that summary instead (CTX-SUM-01).
    pub superseded_segment_ids: Vec<&'a str>,
}

/// The parts of a prompt that do not come from the conversation path, and what the gateway
/// reported for the path's replies.
#[derive(Debug, Clone, Copy)]
pub struct BudgetLayers<'r> {
    pub system_protocol_tokens: u32,
    pub global_rules_tokens: u32,
    pub skill_tokens: u32,
    pub stored_outputs_count: usize,
    pub context_window: u32,
    pub window_is_estimated: bool,
    pub reported: &'r [ReportedContext],
}

/// Applies compaction to `active_path`. A summary is in the context when it is not restored and
/// both of its messages lie on the path; it then replaces every message from its first to its
/// last. Summaries on another branch, and restored ones, leave the path untouched (a restored
/// summary returns its messages, which pi has no counterpart for).
pub fn effective_context<'a>(
    active_path: &'a [MessageNode],
    segments: &'a [CompactionSegment],
) -> EffectiveContext<'a> {
    let index_of: HashMap<&str, usize> = active_path
        .iter()
        .enumerate()
        .map(|(idx, node)| (node.id.as_str(), idx))
        .collect();
    let on_path: Vec<(usize, usize, &'a CompactionSegment)> = segments
        .iter()
        .filter(|segment| !segment.restored)
        .filter_map(|segment| {
            let start = *index_of.get(segment.start_message_id.as_str())?;
            let end = *index_of.get(segment.end_message_id.as_str())?;
            Some((start.min(end), start.max(end), segment))
        })
        .collect();
    let mut summaries_at: HashMap<usize, Vec<&'a CompactionSegment>> = HashMap::new();
    let mut covered: HashSet<usize> = HashSet::new();
    let mut superseded_segment_ids = Vec::new();
    let mut summary_tokens = 0_u32;
    let mut compacted_saved_tokens = 0_u32;
    let mut active_compactions_count = 0_u32;
    for (position, &(first, last, segment)) in on_path.iter().enumerate() {
        // `segments` is oldest first, so of two segments with the same range the later one wins.
        let folded =
            on_path
                .iter()
                .enumerate()
                .any(|(other_position, &(other_first, other_last, _))| {
                    other_position != position
                        && other_first <= first
                        && last <= other_last
                        && (other_first < first || last < other_last || other_position > position)
                });
        if folded {
            superseded_segment_ids.push(segment.id.as_str());
            continue;
        }
        summaries_at.entry(first).or_default().push(segment);
        covered.extend(first..=last);
        summary_tokens = summary_tokens.saturating_add(segment.compacted_tokens);
        compacted_saved_tokens = compacted_saved_tokens.saturating_add(segment.saved_tokens);
        active_compactions_count += 1;
    }

    let mut entries = Vec::with_capacity(active_path.len());
    let mut history_tokens = 0_u32;
    let mut muted_saved_tokens = 0_u32;
    for (idx, node) in active_path.iter().enumerate() {
        if let Some(summaries) = summaries_at.get(&idx) {
            entries.extend(
                summaries
                    .iter()
                    .map(|segment| ContextEntry::Summary(segment)),
            );
        }
        if covered.contains(&idx) {
            continue;
        }
        let tokens = message_token_count(node);
        if node.muted_from_context {
            muted_saved_tokens = muted_saved_tokens.saturating_add(tokens);
        } else {
            history_tokens = history_tokens.saturating_add(tokens);
            entries.push(ContextEntry::Message(node));
        }
    }

    EffectiveContext {
        entries,
        history_tokens,
        muted_saved_tokens,
        summary_tokens,
        compacted_saved_tokens,
        active_compactions_count,
        superseded_segment_ids,
    }
}

impl<'a> EffectiveContext<'a> {
    /// The messages the model sees verbatim, oldest first.
    pub fn messages(&self) -> impl Iterator<Item = &'a MessageNode> + '_ {
        self.entries.iter().filter_map(|entry| match entry {
            ContextEntry::Message(node) => Some(*node),
            ContextEntry::Summary(_) => None,
        })
    }

    /// pi `estimateContextTokens`: walking back from the newest entry, the first assistant
    /// reply with reported usage anchors the count; every message after it is estimated.
    /// Returns `(reported, trailing estimate)`, or `None` when no reply in the context has
    /// valid usage (a summary reached first means the usage predates that compaction).
    fn measured(&self, reported: &[ReportedContext]) -> Option<(u32, u32)> {
        let mut trailing = 0_u32;
        for entry in self.entries.iter().rev() {
            let ContextEntry::Message(node) = entry else {
                return None;
            };
            if node.role == MessageRole::Assistant {
                if let Some(usage) = reported
                    .iter()
                    .find(|usage| usage.message_id == node.id && usage.tokens > 0)
                {
                    return Some((usage.tokens, trailing));
                }
            }
            trailing = trailing.saturating_add(message_token_count(node));
        }
        None
    }

    /// The budget of this context under `layers`, with its total settled.
    pub fn budget(&self, layers: BudgetLayers<'_>) -> TokenBudget {
        let measured = self.measured(layers.reported);
        let mut budget = TokenBudget {
            system_protocol_tokens: layers.system_protocol_tokens,
            global_rules_tokens: layers.global_rules_tokens,
            skill_tokens: layers.skill_tokens,
            history_tokens: self.history_tokens,
            muted_saved_tokens: self.muted_saved_tokens,
            compacted_saved_tokens: self.compacted_saved_tokens,
            active_compactions_count: self.active_compactions_count,
            summary_tokens: self.summary_tokens,
            rag_tokens: 0,
            stored_outputs_count: layers.stored_outputs_count,
            total_context_tokens: 0,
            context_window: layers.context_window,
            utilization_pct: 0.0,
            reported_context_tokens: measured.map(|(reported, _)| reported),
            trailing_estimate_tokens: measured.map_or(0, |(_, trailing)| trailing),
            window_is_estimated: layers.window_is_estimated,
            last_request_cache: None,
            superseded_compaction_ids: self
                .superseded_segment_ids
                .iter()
                .map(|id| (*id).to_string())
                .collect(),
        };
        budget.settle_total();
        budget
    }
}

impl TokenBudget {
    /// Sum of every estimated layer.
    pub fn raw_total(&self) -> u32 {
        let rag = u32::try_from(self.rag_tokens).unwrap_or(u32::MAX);
        self.system_protocol_tokens
            .saturating_add(self.global_rules_tokens)
            .saturating_add(self.skill_tokens)
            .saturating_add(self.summary_tokens)
            .saturating_add(self.history_tokens)
            .saturating_add(rag)
    }

    /// Recomputes the total and the utilization after any figure changed: the reported context
    /// plus the trailing estimate when the gateway reported one, else the sum of the layers.
    pub fn settle_total(&mut self) {
        self.total_context_tokens = match self.reported_context_tokens {
            Some(reported) => reported.saturating_add(self.trailing_estimate_tokens),
            None => self.raw_total(),
        };
        self.utilization_pct =
            context_utilization_pct(self.total_context_tokens, self.context_window);
    }
}

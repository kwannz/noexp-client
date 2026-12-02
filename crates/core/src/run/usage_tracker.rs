//! R7 Gateway-Only Per-Conversation Token Usage Tracker (`crates/core/src/run/usage_tracker.rs`, Layer 2).
//!
//! Hard truth invariant (M18 R7):
//! - Populates usage metrics EXCLUSIVELY from the gateway's reported `usage` fields.
//! - When the gateway omits `usage`, emits `None` (`null` in JSON) with ZERO estimation fallback.
//! - Accumulates per-conversation input/output totals strictly from gateway-reported turns.
//! - Tracks `last_root_context_tokens` / `last_root_context_window` only from requests that sent
//!   the conversation's context, so delegated child sub-runs add to cumulative conversation
//!   totals without clobbering the parent conversation's context occupancy bar.
//! - The occupancy is `GatewayReportedUsage::context_tokens()` of the last such request (pi
//!   `calculateContextTokens`), the same figure the token budget anchors on (CTX-ACCT-01), not the
//!   run's summed input: a reply continued after the output limit resent the context per request.

use std::collections::HashMap;
use std::sync::Mutex;

use kernel::{GatewayReportedUsage, RunUsagePayload};

use crate::run::runner::PreparedRun;

#[derive(Debug, Default, Clone, Copy)]
struct ConvUsageTotals {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    last_root_context_tokens: Option<u64>,
    last_root_context_window: Option<u64>,
    last_root_compaction_threshold: Option<u64>,
}

#[derive(Default)]
pub struct ConversationUsageTracker {
    by_conversation: Mutex<HashMap<String, ConvUsageTotals>>,
}

impl ConversationUsageTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear_conversation(&self, conversation_id: &str) {
        let mut guard = match self.by_conversation.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.remove(conversation_id);
    }

    /// Records gateway-reported usage for a finished model call and constructs the
    /// structured `RunUsagePayload` with zero estimation fallback. `context_request` is the last
    /// HTTP request's own usage when the call sent the conversation's context, `None` otherwise.
    /// `compaction_threshold` is the size above which that context compacts on its own, kept with
    /// the window so the meter marks the real trigger.
    #[allow(clippy::too_many_arguments)]
    pub fn record_turn_usage(
        &self,
        prepared: &PreparedRun,
        turn: u32,
        reported: GatewayReportedUsage,
        context_request: Option<&GatewayReportedUsage>,
        context_window: Option<u64>,
        compaction_threshold: Option<u64>,
    ) -> RunUsagePayload {
        let input_tokens = reported.prompt_tokens.map(u64::from);
        let output_tokens = reported.completion_tokens.map(u64::from);

        let (
            context_tokens,
            effective_window,
            effective_threshold,
            conversation_input_tokens,
            conversation_output_tokens,
        ) = {
            let mut guard = match self.by_conversation.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            let entry = guard
                .entry(prepared.conversation_id.clone())
                .or_insert(ConvUsageTotals {
                    input_tokens: Some(0),
                    output_tokens: Some(0),
                    ..ConvUsageTotals::default()
                });
            entry.input_tokens = entry
                .input_tokens
                .zip(input_tokens)
                .map(|(sum, count)| sum.saturating_add(count));
            entry.output_tokens = entry
                .output_tokens
                .zip(output_tokens)
                .map(|(sum, count)| sum.saturating_add(count));
            if let Some(request) = context_request {
                let context_tokens = request.context_tokens().map(u64::from);
                entry.last_root_context_tokens = context_tokens;
                entry.last_root_context_window = context_window;
                entry.last_root_compaction_threshold = compaction_threshold;
                (
                    context_tokens,
                    context_window,
                    compaction_threshold,
                    entry.input_tokens,
                    entry.output_tokens,
                )
            } else {
                (
                    entry.last_root_context_tokens,
                    entry.last_root_context_window,
                    entry.last_root_compaction_threshold,
                    entry.input_tokens,
                    entry.output_tokens,
                )
            }
        };

        RunUsagePayload {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            turn,
            input_tokens,
            output_tokens,
            context_tokens,
            context_window: effective_window,
            compaction_threshold: effective_threshold,
            conversation_input_tokens,
            conversation_output_tokens,
            seq: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;
    use tokio::sync::watch;

    use super::*;
    use kernel::ReasoningEffort;

    fn make_prepared(run_id: &str, parent_run_id: Option<&str>) -> PreparedRun {
        let (_tx, cancel_rx) = watch::channel(false);
        PreparedRun {
            run_id: run_id.to_string(),
            parent_run_id: parent_run_id.map(ToString::to_string),
            role: parent_run_id.map(|_| "researcher".to_string()),
            conversation_id: "conv-r7".to_string(),
            assistant_message_id: "msg-1".to_string(),
            model_id: "gpt-4.1".to_string(),
            skill_id: None,
            enable_thinking: false,
            reasoning_effort: ReasoningEffort::Default,
            enable_browser: false,
            direct_delegations: Vec::new(),
            preload_skills: Vec::new(),
            should_refine_title: false,
            cancel_rx,
            pending_user_inputs: Vec::new(),
            bot_turn: None,
            directory_wait: std::time::Duration::ZERO,
            enqueued_at: Instant::now(),
            context_epoch: None,
        }
    }

    #[test]
    fn sub_run_accumulates_conversation_totals_without_clobbering_root_context_occupancy() {
        let tracker = ConversationUsageTracker::new();
        let root = make_prepared("run-root", None);
        let child = make_prepared("run-child", Some("run-root"));

        let root_usage = GatewayReportedUsage {
            prompt_tokens: Some(72_000),
            completion_tokens: Some(400),
            total_tokens: Some(72_400),
            cached_tokens: None,
            reasoning_tokens: None,
        };
        let root_payload = tracker.record_turn_usage(
            &root,
            1,
            root_usage,
            Some(&root_usage),
            Some(128_000),
            Some(108_800),
        );
        assert_eq!(root_payload.context_tokens, Some(72_400));
        assert_eq!(root_payload.context_window, Some(128_000));
        assert_eq!(root_payload.conversation_input_tokens, Some(72_000));
        assert_eq!(root_payload.conversation_output_tokens, Some(400));

        // Delegated child sub-run has a short brief (600 prompt tokens) on a smaller window (32_000).
        let child_payload = tracker.record_turn_usage(
            &child,
            1,
            GatewayReportedUsage {
                prompt_tokens: Some(600),
                completion_tokens: Some(150),
                total_tokens: Some(750),
                cached_tokens: None,
                reasoning_tokens: None,
            },
            None,
            Some(32_000),
            Some(27_200),
        );
        assert_eq!(child_payload.input_tokens, Some(600));
        assert_eq!(child_payload.output_tokens, Some(150));
        // Root context occupancy & window MUST NOT be overwritten by the child sub-run!
        assert_eq!(child_payload.context_tokens, Some(72_400));
        assert_eq!(child_payload.context_window, Some(128_000));
        assert_eq!(child_payload.compaction_threshold, Some(108_800));
        // Cumulative conversation totals include the child sub-run's real gateway tokens.
        assert_eq!(child_payload.conversation_input_tokens, Some(72_600));
        assert_eq!(child_payload.conversation_output_tokens, Some(550));
    }
}

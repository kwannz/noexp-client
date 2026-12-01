//! R7 Gateway-Only Per-Conversation Token Usage Tracker (`crates/core/src/run/usage_tracker.rs`, Layer 2).
//!
//! Hard truth invariant (M18 R7):
//! - Populates usage metrics EXCLUSIVELY from the gateway's reported `usage` fields.
//! - When the gateway omits `usage`, emits `None` (`null` in JSON) with ZERO estimation fallback.
//! - Accumulates per-conversation input/output totals strictly from gateway-reported turns.

use std::collections::HashMap;
use std::sync::Mutex;

use kernel::{GatewayReportedUsage, RunUsagePayload};

use crate::run::runner::PreparedRun;

#[derive(Debug, Default, Clone, Copy)]
struct ConvUsageTotals {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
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
    /// structured `RunUsagePayload` with zero estimation fallback.
    pub fn record_turn_usage(
        &self,
        prepared: &PreparedRun,
        turn: u32,
        reported: GatewayReportedUsage,
        context_window: Option<u64>,
    ) -> RunUsagePayload {
        let input_tokens = reported.prompt_tokens.map(u64::from);
        let output_tokens = reported.completion_tokens.map(u64::from);
        let context_tokens = input_tokens;

        let (conversation_input_tokens, conversation_output_tokens) = {
            let mut guard = match self.by_conversation.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            let entry = guard.entry(prepared.conversation_id.clone()).or_default();
            if let Some(inp) = input_tokens {
                entry.input_tokens = Some(match entry.input_tokens {
                    Some(prev) => prev.saturating_add(inp),
                    None => inp,
                });
            }
            if let Some(out) = output_tokens {
                entry.output_tokens = Some(match entry.output_tokens {
                    Some(prev) => prev.saturating_add(out),
                    None => out,
                });
            }
            (entry.input_tokens, entry.output_tokens)
        };

        RunUsagePayload {
            run_id: prepared.run_id.clone(),
            conversation_id: prepared.conversation_id.clone(),
            message_id: prepared.assistant_message_id.clone(),
            turn,
            input_tokens,
            output_tokens,
            context_tokens,
            context_window,
            conversation_input_tokens,
            conversation_output_tokens,
            seq: None,
        }
    }
}

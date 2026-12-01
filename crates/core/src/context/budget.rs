use kernel::{estimate_message_tokens, estimate_tokens, MessageNode, TokenBudget};

/// Computes the layered `TokenBudget` for a compiled prompt (moved out of `kernel` in Stage 5A).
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
    stored_outputs_count: usize,
) -> TokenBudget {
    let system_protocol_tokens = estimate_tokens(system_protocol);
    let global_rules_tokens = estimate_tokens(global_user_rules);
    let skill_tokens = preset_prompt.map_or(0, estimate_tokens);
    let summary_tokens = rolling_summary.map(estimate_tokens).unwrap_or(0);

    let mut history_tokens: u32 = 0;
    let mut muted_saved_tokens: u32 = 0;

    for node in active_path {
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

    let rag_tokens_u32 = u32::try_from(rag_tokens).unwrap_or(u32::MAX);
    let total_context_tokens = system_protocol_tokens
        .saturating_add(global_rules_tokens)
        .saturating_add(skill_tokens)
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
        skill_tokens,
        history_tokens,
        muted_saved_tokens,
        compacted_saved_tokens: 0,
        active_compactions_count: 0,
        summary_tokens,
        rag_tokens,
        stored_outputs_count,
        total_context_tokens,
        context_window,
        utilization_pct,
        calibration_factor: 1.0,
        window_is_estimated: false,
    }
}

/// Apply the observed model calibration to the same raw estimate at every compaction boundary.
pub(crate) fn calibrated_tokens(raw: u32, factor: f64) -> u32 {
    if (factor - 1.0).abs() > 0.005 {
        (f64::from(raw) * factor).round().max(0.0) as u32
    } else {
        raw
    }
}

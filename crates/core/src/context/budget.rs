use kernel::{context_utilization_pct, estimate_tokens, path_history_tokens, AppError, AppResult, MessageNode, ModelSpec, TokenBudget};

/// The model's context window, or an explicit error when NOEXP publishes none: a run is never
/// budgeted or compacted against a guessed window.
pub fn model_context_window(model: &ModelSpec) -> AppResult<u32> {
    match model.context_window {
        Some(window) if window > 0 => Ok(window),
        Some(_) | None => Err(AppError::Gateway(format!(
            "NOEXP publishes no context window for {}, so this conversation cannot be budgeted",
            model.id
        ))),
    }
}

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

    let (history_tokens, muted_saved_tokens) = path_history_tokens(active_path);

    let rag_tokens_u32 = u32::try_from(rag_tokens).unwrap_or(u32::MAX);
    let total_context_tokens = system_protocol_tokens
        .saturating_add(global_rules_tokens)
        .saturating_add(skill_tokens)
        .saturating_add(summary_tokens)
        .saturating_add(history_tokens)
        .saturating_add(rag_tokens_u32);

    let utilization_pct = context_utilization_pct(total_context_tokens, context_window);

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

#[cfg(test)]
mod tests {
    use super::model_context_window;
    use kernel::{published_context_window, ModelSpec};

    #[test]
    fn only_a_published_window_budgets_a_run() {
        let spec = |id: &str| ModelSpec {
            id: id.into(), name: id.into(), provider: String::new(), context_window: published_context_window(id),
            is_estimated: published_context_window(id).is_none(), supported_efforts: Vec::new(),
        };
        let terra = spec(kernel::DEFAULT_MODEL_ID);
        assert_eq!(model_context_window(&terra).expect("Terra's published window"), 1_050_000);
        let other = spec("other-model");
        let error = model_context_window(&other).expect_err("no guessed window");
        assert!(error.to_string().contains("other-model"), "{error}");
    }
}

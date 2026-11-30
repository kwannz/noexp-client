use crate::types::{MessageNode, ModelSpec, TokenBudget};

const MESSAGE_FRAMING_TOKENS: u32 = 4;
const IMAGE_ATTACHMENT_TOKENS: u32 = 256;
const FILE_ATTACHMENT_BASE_TOKENS: u32 = 64;
pub const DEFAULT_OFFLOAD_INLINE_CHARS: usize = 2400;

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

/// UTF-8 char-safe head/tail offloader for oversized tool or SSH outputs.
pub fn offload_large_output(ref_id: &str, raw: &str, max_inline_chars: usize) -> (String, bool) {
    let total_chars = raw.chars().count();
    if max_inline_chars == 0 || total_chars <= max_inline_chars {
        return (raw.to_string(), false);
    }

    let head_chars = ((max_inline_chars as f64) * 0.65).round() as usize;
    let head_chars = head_chars.max(1).min(total_chars);
    let tail_chars = max_inline_chars.saturating_sub(head_chars);
    let tail_chars = tail_chars.min(total_chars.saturating_sub(head_chars));
    let omitted_chars = total_chars.saturating_sub(head_chars + tail_chars);

    let head: String = raw.chars().take(head_chars).collect();
    let tail: String = if tail_chars > 0 {
        raw.chars()
            .skip(total_chars.saturating_sub(tail_chars))
            .collect()
    } else {
        String::new()
    };

    let marker = format!(
        "\n... [offloaded {omitted_chars} chars of {total_chars} total; call fetch_ref(\"{ref_id}\") to read full payload] ...\n"
    );

    let summary = if tail.is_empty() {
        format!("{head}{marker}")
    } else {
        format!("{head}{marker}{tail}")
    };

    (summary, true)
}

pub fn is_claude_provider(model_spec: Option<&ModelSpec>, model_id: &str) -> bool {
    if let Some(spec) = model_spec {
        spec.provider.eq_ignore_ascii_case("claude")
            || spec.provider.eq_ignore_ascii_case("anthropic")
    } else {
        model_id.to_lowercase().starts_with("claude")
    }
}

/// Routes to native Anthropic `/v1/messages` (`x-api-key`) only when `gateway_base_url`
/// explicitly targets Anthropic (`anthropic`) or ends with `/messages`.
pub fn should_use_native_claude_api(
    gateway_base_url: &str,
    model_spec: Option<&ModelSpec>,
    model_id: &str,
) -> bool {
    let base = gateway_base_url
        .trim()
        .trim_end_matches('/')
        .to_ascii_lowercase();
    if base.ends_with("/messages") {
        return true;
    }
    if base.contains("anthropic") {
        return is_claude_provider(model_spec, model_id);
    }
    false
}

/// Pure lookup for curated model context windows shared across `store` and `net`.
pub fn known_model_context_window(model_id: &str) -> u32 {
    match model_id {
        "claude-sonnet-4" | "o3-mini" => 200_000,
        "gpt-4.1" | "deepseek-r1" => 128_000,
        "gemini-2.5-pro" => 1_000_000,
        _ => crate::types::DEFAULT_CONTEXT_WINDOW,
    }
}

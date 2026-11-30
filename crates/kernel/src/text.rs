use crate::types::{MessageNode, ModelSpec};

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

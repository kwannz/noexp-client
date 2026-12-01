use crate::types::{MessageNode, ModelSpec};

const MESSAGE_FRAMING_TOKENS: u32 = 4;
const IMAGE_ATTACHMENT_TOKENS: u32 = 256;
const FILE_ATTACHMENT_BASE_TOKENS: u32 = 64;
pub const DEFAULT_STORED_OUTPUT_INLINE_CHARS: usize = 2400;

/// Estimates token count across ASCII (~4 chars/token) and CJK/Unicode (~1 token/char).
pub fn estimate_tokens(text: &str) -> u32 {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return 0;
    }
    let (mut ascii, mut non_ascii) = (0_usize, 0_usize);
    for ch in trimmed.chars() {
        if ch.is_ascii() { ascii += 1; } else { non_ascii += 1; }
    }
    (((ascii as f64 / 4.0).ceil() as u32) + (non_ascii as u32)).max(1)
}

pub fn estimate_message_tokens(node: &MessageNode) -> u32 {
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
    MESSAGE_FRAMING_TOKENS + estimate_tokens(&node.content) + attachment_tokens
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
/// targets Anthropic (`anthropic`) or ends with `/messages`.
pub fn should_use_native_claude_api(
    gateway_base_url: &str,
    model_spec: Option<&ModelSpec>,
    model_id: &str,
) -> bool {
    let base = gateway_base_url.trim().trim_end_matches('/').to_ascii_lowercase();
    base.ends_with("/messages") || (base.contains("anthropic") && is_claude_provider(model_spec, model_id))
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

/// Shared lowercase hex FIPS 180-4 SHA-256 digest used across `drivers` and `core`.
pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(data) {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Returns true when `url` targets a local loopback endpoint (`localhost`, `127.0.0.1`, `::1`).
pub fn is_loopback_gateway_url(url: &str) -> bool {
    let trimmed = url.trim();
    let Some(rest) = trimmed.strip_prefix("http://").or_else(|| trimmed.strip_prefix("https://")) else { return false; };
    let Some(authority) = rest.split('/').next() else { return false; };
    let host_port = match authority.rsplit('@').next() { Some(hp) => hp, None => authority };
    let host = match host_port.strip_prefix('[') {
        Some(after) => match after.split(']').next() { Some(h) => h, None => return false },
        None => match host_port.split(':').next() { Some(h) => h, None => return false },
    };
    matches!(host.to_ascii_lowercase().as_str(), "localhost" | "127.0.0.1" | "::1")
}

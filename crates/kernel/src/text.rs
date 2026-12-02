use crate::types::MessageNode;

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
        if ch.is_ascii() {
            ascii += 1;
        } else {
            non_ascii += 1;
        }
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
/// One message's tokens: the recorded count when present, otherwise the estimate.
pub fn message_token_count(node: &MessageNode) -> u32 {
    if node.token_count > 0 {
        node.token_count
    } else {
        estimate_message_tokens(node)
    }
}
/// Splits a path into (history tokens sent to the model, tokens saved by muting).
pub fn path_history_tokens(path: &[MessageNode]) -> (u32, u32) {
    path.iter().fold((0, 0), |(history, muted), node| {
        let tokens = message_token_count(node);
        if node.muted_from_context {
            (history, muted.saturating_add(tokens))
        } else {
            (history.saturating_add(tokens), muted)
        }
    })
}
/// Applies the observed model calibration factor to a raw estimate (ignored within ±0.005 of 1.0).
pub fn calibrated_tokens(raw: u32, factor: f64) -> u32 {
    if (factor - 1.0).abs() > 0.005 {
        (f64::from(raw) * factor).round().max(0.0) as u32
    } else {
        raw
    }
}
/// Share of the context window in percent, rounded to two decimals; 0 when the window is unknown.
pub fn context_utilization_pct(total_tokens: u32, context_window: u32) -> f64 {
    if context_window == 0 {
        return 0.0;
    }
    ((f64::from(total_tokens) / f64::from(context_window)) * 100.0 * 100.0).round() / 100.0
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
/// Compares two byte strings in time that depends only on their lengths, never on where they
/// first differ: session ids, CSRF tokens and OAuth `state` values are checked with it.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

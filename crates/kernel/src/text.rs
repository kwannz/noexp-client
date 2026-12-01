use crate::types::MessageNode;

const MESSAGE_FRAMING_TOKENS: u32 = 4;
const IMAGE_ATTACHMENT_TOKENS: u32 = 256;
const FILE_ATTACHMENT_BASE_TOKENS: u32 = 64;
pub const DEFAULT_STORED_OUTPUT_INLINE_CHARS: usize = 2400;

/// Estimates token count across ASCII (~4 chars/token) and CJK/Unicode (~1 token/char).
pub fn estimate_tokens(text: &str) -> u32 {
    let trimmed = text.trim();
    if trimmed.is_empty() { return 0; }
    let (mut ascii, mut non_ascii) = (0_usize, 0_usize);
    for ch in trimmed.chars() { if ch.is_ascii() { ascii += 1; } else { non_ascii += 1; } }
    (((ascii as f64 / 4.0).ceil() as u32) + (non_ascii as u32)).max(1)
}
pub fn estimate_message_tokens(node: &MessageNode) -> u32 {
    let attachment_tokens: u32 = node.attachments.iter().map(|att| {
        if att.kind == "image" { IMAGE_ATTACHMENT_TOKENS } else { FILE_ATTACHMENT_BASE_TOKENS + estimate_tokens(&att.name) }
    }).sum();
    MESSAGE_FRAMING_TOKENS + estimate_tokens(&node.content) + attachment_tokens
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

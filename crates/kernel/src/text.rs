use base64::{engine::general_purpose::STANDARD, Engine};

use crate::error::{AppError, AppResult};
use crate::types::{Attachment, MessageNode};

/// Palace IDs used in collection and secret filenames must remain one-to-one on
/// case-insensitive filesystems. Never normalize an untrusted ID into another palace.
pub fn validate_palace_id(id: &str) -> AppResult<&str> {
    if !id
        .bytes()
        .any(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return Err(AppError::InvalidInput(
            "Invalid palace ID: use lowercase ASCII letters, digits, '-' or '_', with at least one letter or digit; select the original palace ID without spaces or path separators".into(),
        ));
    }
    Ok(id)
}

/// CREAO-02: the most bytes of one text file whose contents go to the model with a message.
const MAX_TEXT_ATTACHMENT_BYTES: usize = 32 * 1024;
/// CREAO-02: the most attachments one message may carry (the composer enforces the same count).
const MAX_MESSAGE_ATTACHMENTS: usize = 10;

fn attachment_text(bytes: &[u8]) -> Option<&str> {
    if bytes.len() > MAX_TEXT_ATTACHMENT_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    (!text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r')))
    .then_some(text)
}

impl Attachment {
    /// The text of a file attachment, decoded from its stored `data:` URL only: a filesystem
    /// path is never opened, and anything that is not bounded UTF-8 text yields `None`.
    pub fn text_content(&self) -> Option<String> {
        if self.kind != "file" {
            return None;
        }
        let (_, data) = self
            .data_url_or_path
            .trim()
            .strip_prefix("data:")?
            .split_once(";base64,")?;
        if data.len() > MAX_TEXT_ATTACHMENT_BYTES.div_ceil(3) * 4 {
            return None;
        }
        let bytes = STANDARD.decode(data).ok()?;
        attachment_text(&bytes).map(str::to_owned)
    }
}

/// CREAO-02: what a new message (sent or queued) may attach. A file attachment must carry its
/// contents as bounded UTF-8 text, so the model reads what the user attached rather than a name.
pub fn validate_message_attachments(attachments: &[Attachment]) -> AppResult<()> {
    if attachments.len() > MAX_MESSAGE_ATTACHMENTS {
        return Err(AppError::InvalidInput(format!(
            "Choose at most {MAX_MESSAGE_ATTACHMENTS} attachments per message."
        )));
    }
    for file in attachments.iter().filter(|file| file.kind == "file") {
        if file.text_content().is_none() {
            return Err(AppError::InvalidInput(format!(
                "{} must be a UTF-8 text file of at most 32 KiB.",
                file.name
            )));
        }
    }
    Ok(())
}

const MESSAGE_FRAMING_TOKENS: u32 = 4;
/// The estimate for one image the model is shown.
pub const IMAGE_ATTACHMENT_TOKENS: u32 = 256;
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
                FILE_ATTACHMENT_BASE_TOKENS
                    + estimate_tokens(&att.name)
                    + att.text_content().as_deref().map_or(0, estimate_tokens)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn file(data_url_or_path: &str) -> Attachment {
        Attachment {
            id: "a".into(),
            kind: "file".into(),
            name: "notes.md".into(),
            mime_type: "text/markdown".into(),
            data_url_or_path: data_url_or_path.into(),
            size_bytes: 0,
        }
    }

    fn data_url(bytes: &[u8]) -> String {
        format!(
            "data:application/octet-stream;base64,{}",
            STANDARD.encode(bytes)
        )
    }

    #[test]
    fn creao_02_file_attachments_carry_only_bounded_utf8_text() {
        let text = "正文\n\tfn run() {}\r\n";
        assert_eq!(
            file(&data_url(text.as_bytes())).text_content().as_deref(),
            Some(text)
        );
        let limit = vec![b'x'; MAX_TEXT_ATTACHMENT_BYTES];
        assert!(file(&data_url(&limit)).text_content().is_some());
        for refused in [
            data_url(&[0xff, 0x01]),
            data_url(b"nul\0byte"),
            data_url(&vec![b'x'; MAX_TEXT_ATTACHMENT_BYTES + 1]),
            "/tmp/Cargo.toml".to_string(),
            "data:text/plain,plain".to_string(),
        ] {
            assert!(file(&refused).text_content().is_none(), "{refused:.40}");
        }
        let image = Attachment {
            kind: "image".into(),
            ..file(&data_url(b"abc"))
        };
        assert!(image.text_content().is_none());
    }

    #[test]
    fn creao_02_new_messages_refuse_unreadable_files_and_too_many_attachments() {
        let good = file(&data_url(b"hello"));
        let image = Attachment {
            kind: "image".into(),
            ..file("data:image/png;base64,AAA")
        };
        assert!(validate_message_attachments(&[good.clone(), image]).is_ok());
        let err = validate_message_attachments(&[file("/etc/hosts")]).unwrap_err();
        assert!(err.to_string().contains("notes.md"), "{err}");
        assert!(validate_message_attachments(&vec![good; MAX_MESSAGE_ATTACHMENTS + 1]).is_err());
    }

    #[test]
    fn creao_02_text_contents_count_toward_the_message_estimate() {
        let mut node: MessageNode = serde_json::from_value(serde_json::json!({
            "id": "n", "conversationId": "c", "parentId": null, "childrenIds": [], "activeChildId": null,
            "role": "user", "model": null, "content": "", "reasoning": null, "mutedFromContext": false,
            "tokenCount": 0, "attachments": [], "tokenUsage": null, "createdAt": "2026-12-03T00:00:00Z"
        }))
        .unwrap();
        node.attachments = vec![file("/tmp/notes.md")];
        let name_only = estimate_message_tokens(&node);
        node.attachments = vec![file(&data_url("x".repeat(4000).as_bytes()))];
        assert_eq!(estimate_message_tokens(&node), name_only + 1000);
    }
}

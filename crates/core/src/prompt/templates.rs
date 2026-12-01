//! Versioned immutable Layer 1 protocol template and untrusted-data boundary helpers (Section 6.4 / S-08).

/// Version identifier of the compiled-in Layer 1 protocol template.
pub const L1_PROTOCOL_VERSION: &str = "v1";

/// Versioned Layer 1 protocol template loaded at compile time so both desktop and server
/// binaries always resolve the exact same immutable text without external path drift.
pub const L1_PROTOCOL_TEMPLATE: &str = include_str!("templates/l1_protocol_v1.md");

const THINKING_ENABLED_LINE: &str = "Chain-of-Thought Protocol: Deep thinking is ENABLED. Wrap your internal step-by-step reasoning inside `<think>...</think>` tags before writing the final answer. Keep the user-facing answer outside `<think>`.";
const THINKING_DISABLED_LINE: &str = "Chain-of-Thought Protocol: Deep thinking is disabled. Respond directly and concisely without emitting `<think>...</think>` blocks unless explicitly required by the model.";

/// Renders the immutable Layer 1 protocol from the versioned template file.
pub fn render_layer1_protocol(enable_thinking: bool) -> String {
    let thinking_line = if enable_thinking {
        THINKING_ENABLED_LINE
    } else {
        THINKING_DISABLED_LINE
    };
    L1_PROTOCOL_TEMPLATE
        .trim_end()
        .replace("{{THINKING_PROTOCOL}}", thinking_line)
}

/// Neutralizes forged XML-like boundary tags (`<tag`, `</tag`, `<system`, `</system`,
/// and all `<untrusted_*>` tags) case-insensitively so untrusted data cannot break out
/// of its isolation wrapper (S-08).
pub fn escape_untrusted_boundary(content: &str, tag: &str) -> String {
    let mut out = String::with_capacity(content.len());
    let lower = content.to_ascii_lowercase();
    let bytes = content.as_bytes();
    let lower_bytes = lower.as_bytes();
    let tag_lower = tag.to_ascii_lowercase();

    let exact_patterns = [
        format!("<{tag_lower}"),
        format!("</{tag_lower}"),
        "<system".to_string(),
        "</system".to_string(),
    ];

    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let slice_lower = &lower_bytes[i..];
            // Neutralize ALL `<untrusted_*` and `</untrusted_*` boundary tags globally
            // (covering `<untrusted_project_context>`, `<untrusted_element>`, `<untrusted_diff>`,
            // `<untrusted_history>`, `<untrusted_draft>`, `<untrusted_user_message>`,
            // `<untrusted_summary>`, `<untrusted_memory>`, `<untrusted_tool_output>`, etc.).
            let is_untrusted_tag =
                slice_lower.starts_with(b"<untrusted_") || slice_lower.starts_with(b"</untrusted_");
            let matched = is_untrusted_tag
                || exact_patterns.iter().any(|pat| {
                    let pb = pat.as_bytes();
                    if !slice_lower.starts_with(pb) {
                        return false;
                    }
                    match slice_lower.get(pb.len()) {
                        None => true,
                        Some(&next) => {
                            next == b'>'
                                || next == b'/'
                                || next.is_ascii_whitespace()
                                || next == b'_'
                        }
                    }
                });
            if matched {
                out.push_str("&lt;");
                i += 1;
                continue;
            }
        }
        // Advance by one full UTF-8 scalar value.
        let ch = content[i..].chars().next().expect("valid UTF-8 boundary");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Wraps untrusted L4/L5/L7 content inside a named boundary element with forged tags neutralized.
pub fn wrap_untrusted_block(tag: &str, attrs: &str, body: &str) -> String {
    let escaped = escape_untrusted_boundary(body, tag);
    let attrs_trimmed = attrs.trim();
    if attrs_trimmed.is_empty() {
        format!("<{tag}>\n{escaped}\n</{tag}>")
    } else {
        format!("<{tag} {attrs_trimmed}>\n{escaped}\n</{tag}>")
    }
}

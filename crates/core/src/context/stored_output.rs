/// UTF-8 char-safe head/tail offloader for oversized tool or SSH outputs.
pub fn store_large_output(ref_id: &str, raw: &str, max_inline_chars: usize) -> (String, bool) {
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

/// Keeps the first `max_chars` Unicode scalars of `text` and appends `marker` when anything
/// was cut; text within the budget is returned unchanged. Never splits a multi-byte char.
pub(crate) fn clip_chars(text: &str, max_chars: usize, marker: &str) -> String {
    match text.char_indices().nth(max_chars) {
        None => text.to_string(),
        Some((cut, _)) => format!("{}{marker}", &text[..cut]),
    }
}

#[cfg(test)]
mod tests {
    use super::clip_chars;

    #[test]
    fn clip_chars_keeps_text_within_budget_unchanged() {
        assert_eq!(clip_chars("你好世界", 4, "..."), "你好世界");
        assert_eq!(clip_chars("", 0, "..."), "");
        assert_eq!(
            clip_chars("  padded  ", 10, "\n...[hook output truncated]"),
            "  padded  "
        );
    }

    #[test]
    fn clip_chars_cuts_on_multibyte_boundaries_with_each_caller_marker() {
        let text = "你好世界Rust项目测试";
        assert_eq!(
            clip_chars(text, 4, "\n...[truncated to 4 chars]"),
            "你好世界\n...[truncated to 4 chars]"
        );
        assert_eq!(clip_chars("😀😁😂🤣", 3, "..."), "😀😁😂...");
        assert_eq!(
            clip_chars("é日本語", 2, "\n...[hook output truncated]"),
            "é日\n...[hook output truncated]"
        );
        assert_eq!(
            clip_chars("中文diff预览", 3, "\n...[diff preview truncated]"),
            "中文d\n...[diff preview truncated]"
        );
        assert_eq!(clip_chars("标题过长", 2, ""), "标题");
        assert_eq!(clip_chars("abc", 0, "..."), "...");
    }
}

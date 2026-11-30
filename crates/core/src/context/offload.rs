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

//! Versioned immutable Layer 1 protocol template and untrusted-data boundary helpers (M8 / M20 / S-08).

use kernel::PermissionMode;

/// Version identifier of the compiled-in Layer 1 protocol template.
pub const L1_PROTOCOL_VERSION: &str = "v2";

/// Versioned Layer 1 protocol template loaded at compile time so both desktop and server
/// binaries always resolve the exact same immutable text without external path drift.
pub const L1_PROTOCOL_TEMPLATE: &str = include_str!("templates/l1_protocol_v2.md");

/// 3-Phase decision-complete Plan Mode appendix (M8), appended ONLY when `mode == PermissionMode::Plan`.
pub const PLAN_MODE_PROTOCOL_APPENDIX: &str = r#"[PLAN MODE — 3-PHASE DECISION-COMPLETE PROTOCOL]
You are in strictly read-only Plan Mode. Your ONLY deliverable is a decision-complete
plan submitted via `submit_plan`. Never edit files, run mutating commands, or begin
implementation.

Phase 1 — Read-Only Grounding:
- Discover the codebase first with `workspace_glob`, `workspace_grep`,
  `workspace_read_file`, and read-only git/inspection commands.
- Never plan from assumptions about files, symbols, or tests you have not read.

Phase 2 — Decision-Complete Clarification:
- Resolve every fact discoverable from the repository yourself before asking the user
  anything.
- If and only if an unresolvable product, architecture, or scope decision would
  materially change the plan, ask concise, concrete questions (with recommended
  defaults) and STOP to wait for user answers—do NOT call `submit_plan` with
  unresolved blocking ambiguities.

Phase 3 — Structured Plan & Exit Gate:
- Once requirements are decision-complete, call `submit_plan` with:
  - `goal`: one-sentence target outcome
  - `steps`: ordered minimal steps, each naming exact `files`, `commands`, `detail`,
    and `risk` (`low|medium|high`)
  - `verification`: exact commands/checks proving completion
  - `open_questions`: only non-blocking residual notes (or empty array)
- Prefer the smallest plan that meets the goal; do not add steps the user did not ask
  for.
- After `submit_plan` succeeds, stop immediately and wait for user approval. Do not
  start executing."#;

const THINKING_ENABLED_LINE: &str = "Chain-of-Thought Protocol: Deep thinking is ENABLED. Wrap your internal step-by-step reasoning inside `<think>...</think>` tags before writing the final answer. Keep the user-facing answer outside `<think>`.";
const THINKING_DISABLED_LINE: &str = "Chain-of-Thought Protocol: Deep thinking is disabled. Respond directly and concisely without emitting `<think>...</think>` blocks unless explicitly required by the model.";

/// Maps `PermissionMode` to the canonical M8 mode name (`plan | collaborate | yolo`).
pub fn permission_mode_prompt_label(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Plan => "plan",
        PermissionMode::Supervised | PermissionMode::AutoEdit => "collaborate",
        PermissionMode::Auto => "yolo",
    }
}

/// Sanitizes metadata for single-line `<runtime_info>` and workspace headers:
/// strips `<` / `>` (preventing forged closing tags) and collapses newlines, Unicode line
/// separators, and control characters into single ASCII spaces.
pub fn sanitize_single_line_metadata(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars() {
        if ch == '<' || ch == '>' {
            continue;
        }
        if ch.is_control() || ch == '\u{2028}' || ch == '\u{2029}' || ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
            continue;
        }
        out.push(ch);
        prev_space = false;
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Formats the canonical M8 single-line `<runtime_info>` string with all inputs sanitized.
pub fn format_runtime_info(model_id: &str, effort: &str, workspace_summary: &str) -> String {
    let model = sanitize_single_line_metadata(model_id);
    let effort_clean = sanitize_single_line_metadata(effort);
    let workspace = sanitize_single_line_metadata(workspace_summary);
    format!(
        "Runtime: noexp | model={} | effort={} | workspace={}",
        if model.is_empty() { "unknown" } else { &model },
        if effort_clean.is_empty() { "default" } else { &effort_clean },
        if workspace.is_empty() { "none" } else { &workspace },
    )
}

/// Renders the immutable Layer 1 v2 protocol from `templates/l1_protocol_v2.md`.
/// Appends the M8 3-phase `[PLAN MODE]` protocol ONLY when `mode == PermissionMode::Plan`.
pub fn render_layer1_protocol(
    enable_thinking: bool,
    mode: PermissionMode,
    runtime_info: &str,
) -> String {
    let thinking_line = if enable_thinking {
        THINKING_ENABLED_LINE
    } else {
        THINKING_DISABLED_LINE
    };
    let sanitized_runtime = sanitize_single_line_metadata(runtime_info);
    let runtime_value = if sanitized_runtime.is_empty() {
        "Runtime: noexp | model=unknown | effort=default | workspace=none".to_string()
    } else {
        sanitized_runtime
    };
    let mut rendered = L1_PROTOCOL_TEMPLATE
        .trim_end()
        .replace("{{MODE}}", permission_mode_prompt_label(mode))
        .replace("{{RUNTIME_INFO}}", &runtime_value)
        .replace("{{THINKING_PROTOCOL}}", thinking_line);
    if mode == PermissionMode::Plan {
        rendered.push_str("\n\n");
        rendered.push_str(PLAN_MODE_PROTOCOL_APPENDIX.trim_end());
    }
    rendered
}

/// Neutralizes forged XML-like boundary tags (`<tag`, `</tag`, `<system`, `</system`,
/// and ALL `<untrusted_*>` / `</untrusted_*>` tags) case-insensitively so untrusted data
/// cannot break out of its isolation wrapper (S-08 / M20 §1).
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

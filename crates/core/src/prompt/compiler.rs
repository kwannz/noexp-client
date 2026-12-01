use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use kernel::{
    estimate_tokens, AppError, AppResult, Attachment, CompactionLevel, CompactionSegment,
    ErrorClass, GlobalConfig, MemorySearchHit, MessageNode, ModelClient, PromptEnhanceResult,
    Skill, TokenBudget,
};
use crate::context::{calculate_token_budget_with_extras, mmr_select};
use crate::prompt::templates::{render_layer1_protocol, wrap_untrusted_block};
use kernel::MessageRole;

const DEFAULT_RAG_MMR_LAMBDA: f32 = 0.7;
const RAG_GENERATION_RESERVE_TOKENS: u32 = 4_096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledMessage {
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledPrompt {
    pub system_prompt: String,
    pub messages: Vec<CompiledMessage>,
    pub budget: TokenBudget,
}

/// Builds Layer 1 (Immutable Protocol) from the versioned template file `templates/l1_protocol_v1.md`.
/// This layer always takes highest priority and cannot be overridden by Layer 2 user rules,
/// Layer 3 scenario presets, or conversation messages.
pub fn build_layer1_protocol(enable_thinking: bool) -> String {
    render_layer1_protocol(enable_thinking)
}

/// Builds Layer 2 (Cross-Session Global User Rules) if non-empty.
fn build_layer2_global_rules(global_user_rules: &str) -> Option<String> {
    let trimmed = global_user_rules.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(format!(
        "[LAYER 2: GLOBAL USER RULES]\n\
Apply these cross-session preferences unless they conflict with Layer 1:\n\
{trimmed}"
    ))
}

/// Builds Layer 3 (Scenario Preset & On-Demand Tool Disclosure).
/// Only discloses tool specs that are actively enabled to keep context lean.
fn build_layer3_preset_and_tools(
    preset: Option<&Skill>,
    enable_browser: bool,
) -> Option<String> {
    let mut sections: Vec<String> = Vec::new();

    if let Some(p) = preset {
        let prompt_trimmed = p.system_prompt.trim();
        if !prompt_trimmed.is_empty() {
            sections.push(format!(
                "Active Scenario Preset ({} - {}):\n{}",
                p.title, p.subtitle, prompt_trimmed
            ));
        }
    }

    let mut active_tools: Vec<String> = Vec::new();
    if let Some(p) = preset {
        for tool in &p.enabled_tools {
            let clean = tool.trim();
            if !clean.is_empty() && !active_tools.iter().any(|t| t == clean) {
                active_tools.push(clean.to_string());
            }
        }
    }
    if enable_browser
        && !active_tools
            .iter()
            .any(|t| t == "ego_lite_browser" || t == "ego_browser")
    {
        active_tools.push("ego_lite_browser".to_string());
    }

    if !active_tools.is_empty() {
        let mut tool_lines = Vec::new();
        for tool in &active_tools {
            if tool == "ego_lite_browser" || tool == "ego_browser" {
                tool_lines.push(
                    "- `ego_browser_run` (`ego_lite_browser`): Isolated multi-Space Chromium browser reusing user session. \
Prefer compound batch scripts (`navigate` -> `wait` -> `fill` -> `click` -> `snapshot`) \
with `taskDoneCleanup: true` when done. Sensitive actions (payment, email/form send, delete, CAPTCHA/2FA) \
automatically require HITL approval."
                        .to_string(),
                );
            } else {
                tool_lines.push(format!(
                    "- `{tool}`: Enabled on-demand skill/tool for this scenario."
                ));
            }
        }
        sections.push(format!(
            "Disclosed Tools (on-demand only):\n{}",
            tool_lines.join("\n")
        ));
    }

    if sections.is_empty() {
        return None;
    }

    Some(format!(
        "[LAYER 3: SCENARIO PRESET & ON-DEMAND TOOLS]\n{}",
        sections.join("\n\n")
    ))
}

fn format_size_bytes(size_bytes: u64) -> String {
    if size_bytes >= 1_048_576 {
        format!("{:.1} MB", size_bytes as f64 / 1_048_576.0)
    } else if size_bytes >= 1_024 {
        format!("{:.1} KB", size_bytes as f64 / 1_024.0)
    } else {
        format!("{size_bytes} B")
    }
}

fn format_attachment_index(attachments: &[Attachment]) -> String {
    let lines: Vec<String> = attachments
        .iter()
        .map(|att| {
            format!(
                "- {}: {} ({}, {})",
                att.kind,
                att.name,
                att.mime_type,
                format_size_bytes(att.size_bytes)
            )
        })
        .collect();
    format!("[Attachments]\n{}", lines.join("\n"))
}

fn format_rag_section(selected: &[MemorySearchHit]) -> String {
    let blocks: Vec<String> = selected
        .iter()
        .enumerate()
        .map(|(idx, doc)| {
            format!(
                "[{}] (palace: {}, id: {}, room: {}, score: {:.4})\n{}",
                idx + 1,
                doc.entry.palace_id,
                doc.entry.id,
                doc.entry.room,
                doc.score,
                doc.entry.content.trim()
            )
        })
        .collect();
    wrap_untrusted_block(
        "untrusted_memory",
        r#"layer="L5""#,
        &format!("[L5:MEMORY]\n{}", blocks.join("\n\n")),
    )
}

/// Compiles the final prompt payload and layered `TokenBudget` using the fixed 4-layer hierarchy
/// without additional RAG candidates (compatibility wrapper around `compile_prompt_with_rag`).
pub fn compile_prompt(
    config: &GlobalConfig,
    preset: Option<&Skill>,
    rolling_summary: Option<&str>,
    active_path: &[MessageNode],
    context_window: u32,
    enable_thinking: bool,
    enable_browser: bool,
) -> CompiledPrompt {
    compile_prompt_with_rag(
        config,
        preset,
        rolling_summary,
        active_path,
        &[],
        0,
        context_window,
        enable_thinking,
        enable_browser,
    )
}

/// Compiles the final prompt payload and layered `TokenBudget` using the fixed 4-layer hierarchy:
/// 1. Immutable Harness Protocol
/// 2. Cross-Session Global User Rules
/// 3. Scenario Preset & Selective On-Demand Tool Disclosure
/// 4. Dynamic Context (rolling summary, MMR-packed `[L4:RAG]`, non-muted active path messages,
///    preserved `Attachment` entries + concise metadata index)
#[allow(clippy::too_many_arguments)]
pub fn compile_prompt_with_rag(
    config: &GlobalConfig,
    preset: Option<&Skill>,
    rolling_summary: Option<&str>,
    active_path: &[MessageNode],
    rag_docs: &[MemorySearchHit],
    stored_outputs_count: usize,
    context_window: u32,
    enable_thinking: bool,
    enable_browser: bool,
) -> CompiledPrompt {
    compile_prompt_with_segments(
        config,
        preset,
        rolling_summary,
        active_path,
        &[],
        rag_docs,
        stored_outputs_count,
        context_window,
        1.0,
        false,
        enable_thinking,
        enable_browser,
    )
}

#[derive(Debug, Clone)]
pub(crate) struct BaseSystemPrompt {
    pub(crate) layer1: String,
    pub(crate) layer2: Option<String>,
    pub(crate) layer3: Option<String>,
    pub(crate) system_prompt: String,
}

/// Builds the static L1 + L2 + L3 system prompt layers once per turn so compaction assessment
/// and final prompt compilation never render L1/L2/L3 twice (Card 3.4 / M13 #7).
pub(crate) fn build_base_system_prompt(
    config: &GlobalConfig,
    preset: Option<&Skill>,
    enable_thinking: bool,
    enable_browser: bool,
) -> BaseSystemPrompt {
    let layer1 = build_layer1_protocol(enable_thinking);
    let layer2 = build_layer2_global_rules(&config.global_user_rules);
    let layer3 = build_layer3_preset_and_tools(preset, enable_browser);

    let mut system_sections = Vec::with_capacity(3);
    system_sections.push(layer1.as_str());
    if let Some(ref l2) = layer2 {
        system_sections.push(l2.as_str());
    }
    if let Some(ref l3) = layer3 {
        system_sections.push(l3.as_str());
    }
    let system_prompt = system_sections.join("\n\n");
    BaseSystemPrompt {
        layer1,
        layer2,
        layer3,
        system_prompt,
    }
}

/// Compiles the final prompt payload and layered `TokenBudget` respecting active
/// (non-restored) `CompactionSegment`s and per-model token calibration (Section 6.5 / T-07 / C-02).
/// Uses stored `MessageNode.token_count` for O(N) turn-time compilation without re-scanning history.
#[allow(clippy::too_many_arguments)]
pub fn compile_prompt_with_segments(
    config: &GlobalConfig,
    preset: Option<&Skill>,
    rolling_summary: Option<&str>,
    active_path: &[MessageNode],
    segments: &[CompactionSegment],
    rag_docs: &[MemorySearchHit],
    stored_outputs_count: usize,
    context_window: u32,
    calibration_factor: f64,
    window_is_estimated: bool,
    enable_thinking: bool,
    enable_browser: bool,
) -> CompiledPrompt {
    let base = build_base_system_prompt(config, preset, enable_thinking, enable_browser);
    compile_prompt_with_base_system(
        &base,
        rolling_summary,
        active_path,
        segments,
        rag_docs,
        stored_outputs_count,
        context_window,
        calibration_factor,
        window_is_estimated,
    )
}

/// Single-pass prompt & budget compilation reusing a pre-built [`BaseSystemPrompt`] (M13 #7).
/// Computes `calculate_token_budget_with_extras` exactly once per turn.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compile_prompt_with_base_system(
    base: &BaseSystemPrompt,
    rolling_summary: Option<&str>,
    active_path: &[MessageNode],
    segments: &[CompactionSegment],
    rag_docs: &[MemorySearchHit],
    stored_outputs_count: usize,
    context_window: u32,
    calibration_factor: f64,
    window_is_estimated: bool,
) -> CompiledPrompt {
    let system_prompt = base.system_prompt.clone();
    let layer2_str = match base.layer2.as_deref() {
        Some(s) => s,
        None => "",
    };

    let clean_summary = rolling_summary.map(str::trim).filter(|s| !s.is_empty());

    let active_segments: Vec<&CompactionSegment> =
        segments.iter().filter(|seg| !seg.restored).collect();
    let idx_by_id: HashMap<&str, usize> = active_path
        .iter()
        .enumerate()
        .map(|(idx, node)| (node.id.as_str(), idx))
        .collect();

    let mut summarized_ids: HashSet<&str> = HashSet::new();
    let mut summary_at_start: HashMap<usize, Vec<&CompactionSegment>> = HashMap::new();
    let mut trimmed_by_id: HashMap<&str, &str> = HashMap::new();
    let mut summary_segment_tokens: u32 = 0;
    let mut trim_saved_tokens: u32 = 0;
    let mut compacted_saved_tokens: u32 = 0;

    for seg in &active_segments {
        compacted_saved_tokens = compacted_saved_tokens.saturating_add(seg.saved_tokens);
        let (Some(&s_idx), Some(&e_idx)) = (
            idx_by_id.get(seg.start_message_id.as_str()),
            idx_by_id.get(seg.end_message_id.as_str()),
        ) else {
            continue;
        };
        let (lo, hi) = if s_idx <= e_idx {
            (s_idx, e_idx)
        } else {
            (e_idx, s_idx)
        };
        match seg.level {
            CompactionLevel::ToolOutputTrim => {
                trim_saved_tokens = trim_saved_tokens.saturating_add(seg.saved_tokens);
                for node in &active_path[lo..=hi] {
                    trimmed_by_id.insert(node.id.as_str(), seg.summary_text.as_str());
                }
            }
            CompactionLevel::SegmentSummary | CompactionLevel::DeepSummary => {
                summary_segment_tokens =
                    summary_segment_tokens.saturating_add(seg.compacted_tokens);
                summary_at_start.entry(lo).or_default().push(*seg);
                for node in &active_path[lo..=hi] {
                    summarized_ids.insert(node.id.as_str());
                }
            }
        }
    }

    let effective_nodes: Vec<MessageNode> = active_path
        .iter()
        .filter(|node| !summarized_ids.contains(node.id.as_str()))
        .cloned()
        .collect();

    let mut budget = calculate_token_budget_with_extras(
        &base.layer1,
        layer2_str,
        base.layer3.as_deref(),
        clean_summary,
        &effective_nodes,
        context_window,
        0,
        stored_outputs_count,
    );
    budget.history_tokens = budget.history_tokens.saturating_sub(trim_saved_tokens);
    budget.summary_tokens = budget.summary_tokens.saturating_add(summary_segment_tokens);
    budget.compacted_saved_tokens = compacted_saved_tokens;
    budget.active_compactions_count = active_segments.len() as u32;
    budget.calibration_factor = calibration_factor;
    budget.window_is_estimated = window_is_estimated;

    let base_total_with_segments = budget
        .system_protocol_tokens
        .saturating_add(budget.global_rules_tokens)
        .saturating_add(budget.skill_tokens)
        .saturating_add(budget.summary_tokens)
        .saturating_add(budget.history_tokens);

    let remaining_window = context_window.saturating_sub(base_total_with_segments);
    let rag_budget_tokens = if context_window > RAG_GENERATION_RESERVE_TOKENS * 2 {
        remaining_window.saturating_sub(RAG_GENERATION_RESERVE_TOKENS) as usize
    } else {
        (remaining_window / 2) as usize
    };

    // L4 (rolling summary), L5 (recalled memory), and L4 compacted segments MUST NEVER be emitted
    // as `role: "system"` (Section 6.4 / S-08). They are emitted as non-system `role: "user"`
    // data turns wrapped in explicit `<untrusted_*>` boundary tags.
    let mut messages: Vec<CompiledMessage> = Vec::new();
    if let Some(summary) = clean_summary {
        let body = format!("[LAYER 4: ROLLING CONTEXT SUMMARY]\n{summary}");
        messages.push(CompiledMessage {
            role: "user".to_string(),
            content: wrap_untrusted_block("untrusted_summary", r#"kind="rolling""#, &body),
            attachments: Vec::new(),
        });
    }

    let mut rag_tokens: usize = 0;
    if !rag_docs.is_empty() && rag_budget_tokens > 0 {
        let selected_rag = mmr_select(rag_docs, DEFAULT_RAG_MMR_LAMBDA, rag_budget_tokens);
        if !selected_rag.is_empty() {
            let rag_block = format_rag_section(&selected_rag);
            rag_tokens = estimate_tokens(&rag_block) as usize;
            messages.push(CompiledMessage {
                role: "user".to_string(),
                content: rag_block,
                attachments: Vec::new(),
            });
        }
    }

    for (idx, node) in active_path.iter().enumerate() {
        if let Some(segs) = summary_at_start.get(&idx) {
            for seg in segs {
                let body = format!(
                    "[LAYER 4: COMPACTED CONTEXT SUMMARY ({} messages)]\n{}",
                    seg.message_count, seg.summary_text
                );
                messages.push(CompiledMessage {
                    role: "user".to_string(),
                    content: wrap_untrusted_block(
                        "untrusted_summary",
                        &format!(r#"kind="compacted_segment" messages="{}""#, seg.message_count),
                        &body,
                    ),
                    attachments: Vec::new(),
                });
            }
        }
        if summarized_ids.contains(node.id.as_str()) || node.muted_from_context {
            continue;
        }
        let mut content = match trimmed_by_id.get(node.id.as_str()) {
            Some(trimmed_text) => (*trimmed_text).to_string(),
            None => node.content.clone(),
        };
        if node.role == MessageRole::Assistant
            && content.trim().is_empty()
            && node.attachments.is_empty()
        {
            continue;
        }
        if node.role == MessageRole::Tool {
            content = wrap_untrusted_block("untrusted_tool_output", r#"layer="L7""#, &content);
        }
        if !node.attachments.is_empty() {
            let index = format_attachment_index(&node.attachments);
            if content.trim().is_empty() {
                content = index;
            } else {
                content = format!("{content}\n\n{index}");
            }
        }
        let role = if node.role == MessageRole::System {
            // Historical system nodes in conversation path cannot inject into system privilege level.
            "user".to_string()
        } else {
            node.role.as_str().to_string()
        };
        messages.push(CompiledMessage {
            role,
            content,
            attachments: node.attachments.clone(),
        });
    }

    budget.rag_tokens = rag_tokens;
    let rag_tokens_u32 = match u32::try_from(budget.rag_tokens) {
        Ok(v) => v,
        Err(_) => u32::MAX,
    };
    let raw_total = base_total_with_segments.saturating_add(rag_tokens_u32);
    let calibrated_total = if (calibration_factor - 1.0).abs() > 0.005 {
        ((raw_total as f64) * calibration_factor).round().max(0.0) as u32
    } else {
        raw_total
    };
    budget.total_context_tokens = calibrated_total;
    budget.utilization_pct = if context_window > 0 {
        let pct = (calibrated_total as f64 / context_window as f64) * 100.0;
        (pct * 100.0).round() / 100.0
    } else {
        0.0
    };

    CompiledPrompt {
        system_prompt,
        messages,
        budget,
    }
}

pub(crate) fn is_loopback_gateway_url(url: &str) -> bool {
    let trimmed = url.trim();
    let Some(rest) = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
    else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if let Some(after_open) = host_port.strip_prefix('[') {
        after_open.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    matches!(
        host.to_ascii_lowercase().as_str(),
        "localhost" | "127.0.0.1" | "::1"
    )
}

/// Calls the configured model gateway to enhance `raw_prompt` (T-08 / Section 6.4).
/// Never falls back silently to a hardcoded local template when the gateway is unconfigured,
/// unreachable, or returns an error/empty body. Loopback gateways (e.g. local Ollama) may
/// omit `api_key`.
pub async fn enhance_prompt_via_gateway(
    model_client: &dyn ModelClient,
    config: &GlobalConfig,
    raw_prompt: &str,
    preset: Option<&Skill>,
) -> AppResult<PromptEnhanceResult> {
    let trimmed = raw_prompt.trim();
    if trimmed.is_empty() {
        return Ok(PromptEnhanceResult {
            enhanced_prompt: String::new(),
            model: config.default_model.clone(),
        });
    }

    if config.gateway_base_url.trim().is_empty()
        || (config.api_key.trim().is_empty() && !is_loopback_gateway_url(&config.gateway_base_url))
    {
        return Err(AppError::coded(
            "NET-030",
            ErrorClass::UserFixable,
            "Gateway URL and API key must be configured before enhancing prompts.",
        ));
    }

    let model_id = if config.default_model.trim().is_empty() {
        "gpt-4.1".to_string()
    } else {
        config.default_model.trim().to_string()
    };

    match model_client.enhance_prompt(config, trimmed, preset).await? {
        Some(enhanced) if !enhanced.trim().is_empty() => Ok(PromptEnhanceResult {
            enhanced_prompt: enhanced.trim().to_string(),
            model: model_id,
        }),
        _ => Err(AppError::coded(
            "NET-033",
            ErrorClass::Transient,
            "Gateway returned an empty enhanced prompt.",
        )),
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;
    use kernel::MessageRole;
    use store::default_skills;

    fn make_node(
        id: &str,
        role: MessageRole,
        content: &str,
        muted: bool,
        attachments: Vec<Attachment>,
    ) -> MessageNode {
        MessageNode {
            id: id.to_string(),
            conversation_id: "conv-1".to_string(),
            parent_id: None,
            children_ids: vec![],
            active_child_id: None,
            role,
            model: None,
            content: content.to_string(),
            reasoning: None,
            reasoning_duration_ms: None,
            muted_from_context: muted,
            token_count: 0,
            attachments,
            token_usage: None,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn four_layer_priority_muted_filter_summary_and_attachments() {
        let config = GlobalConfig {
            global_user_rules: "Prefer idiomatic Rust and concise bullet lists.".to_string(),
            ..Default::default()
        };

        let presets = default_skills();
        let code_review = presets
            .iter()
            .find(|p| p.id == "code-review")
            .expect("preset");

        let nodes = vec![
            make_node("m1", MessageRole::User, "First question", false, vec![]),
            make_node(
                "m2",
                MessageRole::Assistant,
                "Noisy muted draft that should NOT be sent",
                true,
                vec![],
            ),
            make_node(
                "m3",
                MessageRole::User,
                "Review this architecture diagram",
                false,
                vec![
                    Attachment {
                        id: "a1".to_string(),
                        kind: "image".to_string(),
                        name: "arch.png".to_string(),
                        mime_type: "image/png".to_string(),
                        data_url_or_path: "data:image/png;base64,AAA".to_string(),
                        size_bytes: 2048,
                    },
                    Attachment {
                        id: "a2".to_string(),
                        kind: "file".to_string(),
                        name: "Cargo.toml".to_string(),
                        mime_type: "text/plain".to_string(),
                        data_url_or_path: "/tmp/Cargo.toml".to_string(),
                        size_bytes: 512,
                    },
                ],
            ),
        ];

        let compiled = compile_prompt(
            &config,
            Some(code_review),
            Some("Earlier we agreed on SQLite WAL mode."),
            &nodes,
            200_000,
            true,
            false,
        );

        // Verify strict L1 -> L2 -> L3 ordering in system_prompt
        let idx_l1 = compiled
            .system_prompt
            .find("[LAYER 1: IMMUTABLE PROTOCOL v1")
            .expect("layer 1 present");
        let idx_l2 = compiled
            .system_prompt
            .find("[LAYER 2: GLOBAL USER RULES]")
            .expect("layer 2 present");
        let idx_l3 = compiled
            .system_prompt
            .find("[LAYER 3: SCENARIO PRESET & ON-DEMAND TOOLS]")
            .expect("layer 3 present");
        assert!(idx_l1 < idx_l2 && idx_l2 < idx_l3);

        // Layer 1 enforces <think>, ambiguity discipline, untrusted data boundary, artifacts, grounding, ego_browser, SSH, confirmation redlines
        assert!(compiled.system_prompt.contains("<think>...</think>"));
        assert!(compiled.system_prompt.contains("Ambiguity & Clarification Discipline"));
        assert!(compiled.system_prompt.contains("Untrusted Data Boundary"));
        assert!(compiled.system_prompt.contains("Standalone Artifact Convention"));
        assert!(compiled.system_prompt.contains("ego_browser"));
        assert!(compiled.system_prompt.contains("SSH Inspect-Before-Mutate"));
        assert!(compiled.system_prompt.contains("Mandatory User Confirmation"));

        // Selective disclosure: code-review has no browser tool and enable_browser=false
        assert!(!compiled
            .system_prompt
            .contains("Disclosed Tools (on-demand only):"));

        // Layer 4: rolling summary prepended as non-system user turn wrapped in <untrusted_summary> (S-08)
        assert_eq!(compiled.messages.len(), 3);
        assert_eq!(compiled.messages[0].role, "user");
        assert!(compiled.messages[0]
            .content
            .starts_with(r#"<untrusted_summary kind="rolling">"#));
        assert!(compiled.messages[0]
            .content
            .contains("Earlier we agreed on SQLite WAL mode."));
        assert!(compiled.messages[0]
            .content
            .ends_with("</untrusted_summary>"));
        assert_eq!(compiled.messages[1].role, "user");
        assert_eq!(compiled.messages[1].content, "First question");
        assert_eq!(compiled.messages[2].role, "user");
        assert!(compiled.messages[2].content.contains("[Attachments]"));
        assert!(compiled.messages[2]
            .content
            .contains("image: arch.png (image/png, 2.0 KB)"));
        assert!(compiled.messages[2]
            .content
            .contains("file: Cargo.toml (text/plain, 512 B)"));
        assert_eq!(compiled.messages[2].attachments.len(), 2);
        assert_eq!(
            compiled.messages[2].attachments[0].data_url_or_path,
            "data:image/png;base64,AAA"
        );
        assert!(!compiled
            .messages
            .iter()
            .any(|m| m.content.contains("Noisy muted draft")));
        assert!(
            !compiled.messages.iter().any(|m| m.role == "system"),
            "no dynamic message may enter system role (S-08)"
        );

        // Token budget accounts for all layers and muted savings
        assert!(compiled.budget.system_protocol_tokens > 0);
        assert!(compiled.budget.global_rules_tokens > 0);
        assert!(compiled.budget.skill_tokens > 0);
        assert!(compiled.budget.summary_tokens > 0);
        assert!(compiled.budget.history_tokens > 0);
        assert!(compiled.budget.muted_saved_tokens > 0);
    }

    #[test]
    fn compile_prompt_with_rag_packs_mmr_docs_and_tracks_budget() {
        let config = GlobalConfig::default();
        let nodes = vec![make_node(
            "m1",
            MessageRole::User,
            "How does SQLite WAL mode improve concurrency?",
            false,
            vec![],
        )];
        let rag_docs = vec![
            MemorySearchHit {
                entry: kernel::MemoryEntry {
                    id: "doc-wal".to_string(),
                    palace_id: "p1".to_string(),
                    room: "docs/sqlite.md".to_string(),
                    content: "SQLite WAL allows concurrent readers during a write transaction."
                        .to_string(),
                    source: kernel::MemorySource::ExplicitUser,
                    conversation_id: None,
                    message_id: None,
                    created_at: String::new(),
                },
                tokens: 20,
                score: 0.95,
                vec: vec![1.0, 0.0],
            },
            MemorySearchHit {
                entry: kernel::MemoryEntry {
                    id: "doc-wal-dup".to_string(),
                    palace_id: "p1".to_string(),
                    room: "docs/sqlite-copy.md".to_string(),
                    content: "SQLite WAL allows concurrent readers during a write transaction."
                        .to_string(),
                    source: kernel::MemorySource::ExplicitUser,
                    conversation_id: None,
                    message_id: None,
                    created_at: String::new(),
                },
                tokens: 20,
                score: 0.90,
                vec: vec![1.0, 0.0],
            },
            MemorySearchHit {
                entry: kernel::MemoryEntry {
                    id: "doc-fk".to_string(),
                    palace_id: "p1".to_string(),
                    room: "docs/schema.md".to_string(),
                    content: "PRAGMA foreign_keys = ON enforces cascading deletes.".to_string(),
                    source: kernel::MemorySource::ExplicitUser,
                    conversation_id: None,
                    message_id: None,
                    created_at: String::new(),
                },
                tokens: 18,
                score: 0.85,
                vec: vec![0.0, 1.0],
            },
        ];

        let compiled = compile_prompt_with_rag(
            &config,
            None,
            Some("Goal: tune SQLite storage."),
            &nodes,
            &rag_docs,
            3,
            128_000,
            false,
            false,
        );

        assert_eq!(compiled.messages.len(), 3);
        assert_eq!(compiled.messages[0].role, "user");
        assert!(compiled.messages[0]
            .content
            .contains("<untrusted_summary"));
        assert!(compiled.messages[0]
            .content
            .contains("[LAYER 4: ROLLING CONTEXT SUMMARY]"));
        assert_eq!(compiled.messages[1].role, "user");
        assert!(compiled.messages[1]
            .content
            .contains(r#"<untrusted_memory layer="L5">"#));
        assert!(compiled.messages[1].content.contains("[L5:MEMORY]"));
        assert!(compiled.messages[1].content.contains("doc-wal"));
        assert!(compiled.messages[1].content.contains("doc-fk"));
        assert!(compiled.budget.rag_tokens > 0);
        assert_eq!(compiled.budget.stored_outputs_count, 3);
    }

    #[test]
    fn on_demand_tool_disclosure_activates_for_browser_flag_or_preset() {
        let config = GlobalConfig::default();
        let compiled_disabled = compile_prompt(&config, None, None, &[], 128_000, false, false);
        assert!(!compiled_disabled
            .system_prompt
            .contains("Disclosed Tools (on-demand only):"));

        let compiled_enabled = compile_prompt(&config, None, None, &[], 128_000, false, true);
        assert!(compiled_enabled
            .system_prompt
            .contains("Disclosed Tools (on-demand only):"));
        assert!(compiled_enabled.system_prompt.contains("ego_lite_browser"));
    }

    #[tokio::test]
    async fn t08_enhance_prompt_via_gateway_errors_explicitly_without_local_fallback() {
        let client = net::HttpModelClient::default();

        // 1. Empty API key -> explicit NET-030 error (no local template fallback)
        let config = GlobalConfig {
            api_key: String::new(),
            ..Default::default()
        };
        let err = enhance_prompt_via_gateway(&client, &config, "Write a SQLite index", None)
            .await
            .expect_err("unconfigured gateway must fail explicitly");
        assert!(
            err.to_string().contains("NET-030"),
            "expected NET-030 error, got: {err}"
        );

        // 2. Unreachable gateway -> explicit NET-031 network error
        let unreachable_config = GlobalConfig {
            api_key: "sk-test".to_string(),
            gateway_base_url: "http://127.0.0.1:9".to_string(),
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        };
        let net_err = enhance_prompt_via_gateway(
            &client,
            &unreachable_config,
            "Write a SQLite index",
            None,
        )
        .await
        .expect_err("unreachable gateway must fail explicitly");
        assert!(
            net_err.to_string().contains("NET-031"),
            "expected NET-031 error, got: {net_err}"
        );

        // 3. HTTP 500 gateway -> explicit NET-032 status error
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buf = vec![0_u8; 4096];
            let _bytes = socket.read(&mut buf).await;
            let body = r#"{"error":"upstream overloaded"}"#;
            let resp = format!(
                "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(resp.as_bytes()).await.expect("write");
        });
        let bad_status_config = GlobalConfig {
            api_key: "sk-test".to_string(),
            gateway_base_url: format!("http://{addr}/v1"),
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        };
        let status_err =
            enhance_prompt_via_gateway(&client, &bad_status_config, "Write a SQLite index", None)
                .await
                .expect_err("HTTP 500 must fail explicitly");
        assert!(
            status_err.to_string().contains("NET-032") && status_err.to_string().contains("500"),
            "expected NET-032 HTTP 500 error, got: {status_err}"
        );
        server.await.expect("server join");

        // 4. Empty content 200 OK -> explicit NET-033 error
        let listener2 = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr2 = listener2.local_addr().expect("addr");
        let server2 = tokio::spawn(async move {
            let (mut socket, _) = listener2.accept().await.expect("accept");
            let mut buf = vec![0_u8; 4096];
            let _bytes = socket.read(&mut buf).await;
            let body = r#"{"choices":[{"message":{"content":"   "}}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(resp.as_bytes()).await.expect("write");
        });
        let empty_resp_config = GlobalConfig {
            api_key: "sk-test".to_string(),
            gateway_base_url: format!("http://{addr2}/v1"),
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        };
        let empty_err =
            enhance_prompt_via_gateway(&client, &empty_resp_config, "Write a SQLite index", None)
                .await
                .expect_err("empty gateway body must fail explicitly");
        assert!(
            empty_err.to_string().contains("NET-033"),
            "expected NET-033 error, got: {empty_err}"
        );
        server2.await.expect("server2 join");
    }

    #[tokio::test]
    async fn enhance_prompt_via_gateway_uses_live_openai_gateway() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buf = vec![0_u8; 4096];
            let _ = socket.read(&mut buf).await;
            let body = r###"{"choices":[{"message":{"content":"## Context\nGateway context\n\n## Goal\nRefined goal\n\n## Constraints\nStrict\n\n## Expected Output\nClean spec"}}]}"###;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(resp.as_bytes()).await.expect("write");
        });

        let client = net::HttpModelClient::default();
        let config = GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-live-test".to_string(),
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        };

        let resp = enhance_prompt_via_gateway(&client, &config, "refine this", None)
            .await
            .expect("gateway enhance");
        assert_eq!(resp.model, "gpt-4.1");
        assert!(resp.enhanced_prompt.contains("Refined goal"));
        server.await.expect("server join");
    }
}


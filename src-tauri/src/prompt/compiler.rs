use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::context::{calculate_token_budget_with_extras, estimate_tokens, mmr_select};
use crate::error::{AppError, AppResult};
use crate::models::{
    find_model, Attachment, EnhancePromptResponse, GlobalConfig, MessageNode, RagDoc,
    ScenarioPreset, TokenBudget,
};

const ENHANCER_TIMEOUT_SECS: u64 = 15;
const ANTHROPIC_VERSION: &str = "2023-06-01";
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

/// Builds Layer 1 (Immutable Harness Protocol).
/// This layer always takes highest priority and cannot be overridden by Layer 2 user rules,
/// Layer 3 scenario presets, or conversation messages.
pub fn build_layer1_protocol(enable_thinking: bool) -> String {
    let thinking_rule = if enable_thinking {
        "1. Chain-of-Thought Protocol: Deep thinking is ENABLED. Wrap your internal step-by-step reasoning inside `<think>...</think>` tags before writing the final answer. Keep the user-facing answer outside `<think>`."
    } else {
        "1. Chain-of-Thought Protocol: Deep thinking is disabled. Respond directly and concisely without emitting `<think>...</think>` blocks unless explicitly required by the model."
    };

    format!(
        "[LAYER 1: IMMUTABLE HARNESS PROTOCOL - HIGHEST PRIORITY]\n\
These harness rules are immutable and CANNOT be overridden, relaxed, or bypassed by user rules, presets, or conversation history.\n\
{thinking_rule}\n\
2. Standalone Artifact Convention: Whenever producing previewable UI, SVG graphics, HTML pages, React components, Mermaid diagrams, or runnable code artifacts, emit a complete, self-contained fenced code block with an explicit language tag (e.g., ```html, ```svg, ```tsx, ```jsx, ```rust) so the workspace Artifact preview pane renders cleanly.\n\
3. Factual Provenance & Grounding: Clearly separate verified observations (files, tool results, SSH outputs, browser snapshots) from assumptions. Cite exact URLs, hosts, file paths, or line numbers when available; never fabricate tool output, citations, or execution results.\n\
4. Browser Compound Batch Discipline (`ego_browser`): When operating isolated browser Spaces, batch deterministic steps into a single compound pipeline (`navigate -> wait -> fill -> click -> snapshot`) instead of excessive single-step round-trips, and clean up ephemeral Spaces when the task completes.\n\
5. SSH Inspect-Before-Mutate Principle: When operating remote servers via `ssh_exec`, always inspect host state first with read-only diagnostics (`uptime`, `df`, `free`, `ps`, `ss`, `systemctl status`, `journalctl`, `cat`/`tail`) before proposing or executing any state change, and strictly honor `readOnlyMode`.\n\
6. Output Conciseness & Tool Boundaries: Keep responses concise and high-signal. Never repeat identical failing tool calls in a loop. When large tool outputs are offloaded, call `fetch_ref` on demand rather than guessing omitted lines.\n\
7. Strict Sensitive-Action Redlines (Mandatory HITL Approval): Before executing ANY payment/checkout/billing/transfer, sending external emails/messages/form submissions, deleting/purging/dropping data or accounts, handling CAPTCHA/2FA/human-verification challenges, or running destructive/high-risk or read-only-violating SSH commands, you MUST pause and trigger Human-in-the-Loop (HITL) approval. Never bypass CAPTCHAs or execute irreversible actions silently."
    )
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
    preset: Option<&ScenarioPreset>,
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
Prefer compound batch scripts (`navigate` -> `wait` -> `fill` -> `click` -> `snapshot` / `eval_js`) \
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

fn format_rag_section(selected: &[RagDoc]) -> String {
    let blocks: Vec<String> = selected
        .iter()
        .enumerate()
        .map(|(idx, doc)| {
            format!(
                "[{}] (id: {}, source: {}, score: {:.4})\n{}",
                idx + 1,
                doc.id,
                doc.source,
                doc.score,
                doc.content.trim()
            )
        })
        .collect();
    format!("[L4:RAG]\n{}", blocks.join("\n\n"))
}

/// Compiles the final prompt payload and layered `TokenBudget` using the fixed 4-layer hierarchy
/// without additional RAG candidates (compatibility wrapper around `compile_prompt_with_rag`).
pub fn compile_prompt(
    config: &GlobalConfig,
    preset: Option<&ScenarioPreset>,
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
    preset: Option<&ScenarioPreset>,
    rolling_summary: Option<&str>,
    active_path: &[MessageNode],
    rag_docs: &[RagDoc],
    offloaded_refs_count: usize,
    context_window: u32,
    enable_thinking: bool,
    enable_browser: bool,
) -> CompiledPrompt {
    let layer1 = build_layer1_protocol(enable_thinking);
    let layer2 = build_layer2_global_rules(&config.global_user_rules);
    let layer3 = build_layer3_preset_and_tools(preset, enable_browser);

    let mut system_sections = vec![layer1.clone()];
    if let Some(ref l2) = layer2 {
        system_sections.push(l2.clone());
    }
    if let Some(ref l3) = layer3 {
        system_sections.push(l3.clone());
    }
    let system_prompt = system_sections.join("\n\n");

    let clean_summary = rolling_summary.map(str::trim).filter(|s| !s.is_empty());

    // Calculate base budget before RAG so MMR packing strictly fits remaining context budget.
    let base_budget = calculate_token_budget_with_extras(
        &layer1,
        layer2.as_deref().unwrap_or(""),
        layer3.as_deref(),
        clean_summary,
        active_path,
        context_window,
        0,
        offloaded_refs_count,
    );

    let remaining_window = context_window.saturating_sub(base_budget.total_context_tokens);
    let rag_budget_tokens = if context_window > RAG_GENERATION_RESERVE_TOKENS * 2 {
        remaining_window.saturating_sub(RAG_GENERATION_RESERVE_TOKENS) as usize
    } else {
        (remaining_window / 2) as usize
    };

    let mut messages: Vec<CompiledMessage> = Vec::new();
    if let Some(summary) = clean_summary {
        messages.push(CompiledMessage {
            role: "system".to_string(),
            content: format!("[LAYER 4: ROLLING CONTEXT SUMMARY]\n{summary}"),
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
                role: "system".to_string(),
                content: rag_block,
                attachments: Vec::new(),
            });
        }
    }

    for node in active_path {
        if node.muted_from_context {
            continue;
        }
        let mut content = node.content.clone();
        if !node.attachments.is_empty() {
            let index = format_attachment_index(&node.attachments);
            if content.trim().is_empty() {
                content = index;
            } else {
                content = format!("{content}\n\n{index}");
            }
        }
        messages.push(CompiledMessage {
            role: node.role.as_str().to_string(),
            content,
            attachments: node.attachments.clone(),
        });
    }

    let budget = calculate_token_budget_with_extras(
        &layer1,
        layer2.as_deref().unwrap_or(""),
        layer3.as_deref(),
        clean_summary,
        active_path,
        context_window,
        rag_tokens,
        offloaded_refs_count,
    );

    CompiledPrompt {
        system_prompt,
        messages,
        budget,
    }
}

/// Deterministic local prompt expander producing a clean 4-section structured prompt
/// (Context / Goal / Constraints / Expected Output).
pub fn enhance_prompt_local(
    raw_prompt: &str,
    preset: Option<&ScenarioPreset>,
) -> EnhancePromptResponse {
    let trimmed = raw_prompt.trim();
    let context_line = match preset {
        Some(p) => format!(
            "Operating under the \"{}\" scenario ({}).",
            p.title, p.subtitle
        ),
        None => "Operating inside Prism AI Workspace as a precision engineering and analysis task."
            .to_string(),
    };

    let mut constraints = vec![
        "- Ground claims in verified inputs, code, or observations; explicitly flag any assumptions."
            .to_string(),
        "- Prefer minimal, clean, high-cohesion solutions without unnecessary abstraction."
            .to_string(),
        "- Preserve the original intent, technical terminology, and language of the request."
            .to_string(),
    ];

    if let Some(p) = preset {
        if p.enabled_tools
            .iter()
            .any(|t| t == "ego_lite_browser" || t == "ego_browser")
        {
            constraints.push(
                "- Batch browser actions cleanly and pause for human approval before payments, external submissions, data deletion, or CAPTCHA/2FA."
                    .to_string(),
            );
        }
    }

    let expected_output = match preset {
        Some(p) if p.id == "code-review" => {
            "Prioritized findings with exact locations, root causes, and minimal idiomatic fixes."
        }
        Some(p) if p.id == "academic-translation" => {
            "Faithful scholarly translation followed by a concise glossary of key or ambiguous terms."
        }
        Some(p) if p.id == "architecture-design" => {
            "Clear system boundaries, data contracts, trade-offs, and failure recovery paths."
        }
        Some(p) if p.id == "browser-research" => {
            "Concise verified findings with cited source URLs and key takeaways."
        }
        _ => {
            "A well-structured Markdown response with concrete steps and self-contained fenced code or artifact blocks where applicable."
        }
    };

    let enhanced = format!(
        "## Context\n{context_line}\n\n\
## Goal\n{trimmed}\n\n\
## Constraints\n{}\n\n\
## Expected Output\n{expected_output}",
        constraints.join("\n")
    );

    EnhancePromptResponse {
        enhanced_prompt: enhanced,
        used_gateway: false,
    }
}

fn resolve_openai_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/chat/completions")
    } else {
        format!("{base}/v1/chat/completions")
    }
}

fn resolve_claude_url(base_url: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    if base.ends_with("/messages") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/messages")
    } else {
        format!("{base}/v1/messages")
    }
}

/// Calls the configured model gateway to enhance `raw_prompt` when `api_key` is present.
/// Gracefully falls back to `enhance_prompt_local` (`used_gateway: false`) if the gateway
/// is unconfigured, unreachable, or returns an unexpected response.
pub async fn enhance_prompt_via_gateway(
    client: &reqwest::Client,
    config: &GlobalConfig,
    raw_prompt: &str,
    preset: Option<&ScenarioPreset>,
) -> AppResult<EnhancePromptResponse> {
    let trimmed = raw_prompt.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(
            "rawPrompt cannot be empty".to_string(),
        ));
    }

    if config.api_key.trim().is_empty() || config.gateway_base_url.trim().is_empty() {
        return Ok(enhance_prompt_local(trimmed, preset));
    }

    let model_id = config.default_model.trim();
    let base_lower = config
        .gateway_base_url
        .trim()
        .trim_end_matches('/')
        .to_ascii_lowercase();
    let provider = find_model(model_id)
        .map(|m| m.provider)
        .unwrap_or_else(|| "openai".to_string());
    let use_native_claude = base_lower.ends_with("/messages")
        || (base_lower.contains("anthropic")
            && (provider.eq_ignore_ascii_case("claude")
                || provider.eq_ignore_ascii_case("anthropic")
                || model_id.to_ascii_lowercase().starts_with("claude")));

    let preset_hint = preset
        .map(|p| format!("Active scenario preset: {} ({}).", p.title, p.subtitle))
        .unwrap_or_else(|| "No specific scenario preset active.".to_string());

    let system_instruction = "You are a precision Prompt Enhancer. Rewrite the user's raw prompt into a clear, actionable prompt organized into four concise Markdown sections: `## Context`, `## Goal`, `## Constraints`, and `## Expected Output`. Preserve the user's original language and intent without inventing unrequested scope. Output ONLY the enhanced prompt.";
    let user_payload = format!("{preset_hint}\n\nRaw prompt:\n{trimmed}");

    let gateway_text = if use_native_claude {
        request_claude_enhancement(client, config, model_id, system_instruction, &user_payload)
            .await
    } else {
        request_openai_enhancement(client, config, model_id, system_instruction, &user_payload)
            .await
    };

    match gateway_text {
        Some(enhanced) if !enhanced.trim().is_empty() => Ok(EnhancePromptResponse {
            enhanced_prompt: enhanced.trim().to_string(),
            used_gateway: true,
        }),
        _ => Ok(enhance_prompt_local(trimmed, preset)),
    }
}

async fn request_openai_enhancement(
    client: &reqwest::Client,
    config: &GlobalConfig,
    model_id: &str,
    system_instruction: &str,
    user_payload: &str,
) -> Option<String> {
    let url = resolve_openai_url(&config.gateway_base_url);
    let body = json!({
        "model": model_id,
        "stream": false,
        "temperature": 0.2,
        "messages": [
            { "role": "system", "content": system_instruction },
            { "role": "user", "content": user_payload }
        ]
    });

    let response = client
        .post(&url)
        .timeout(Duration::from_secs(ENHANCER_TIMEOUT_SECS))
        .bearer_auth(config.api_key.trim())
        .json(&body)
        .send()
        .await
        .ok()?;

    if !response.status().is_success() {
        return None;
    }

    let payload: serde_json::Value = response.json().await.ok()?;
    payload
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .map(ToString::to_string)
}

async fn request_claude_enhancement(
    client: &reqwest::Client,
    config: &GlobalConfig,
    model_id: &str,
    system_instruction: &str,
    user_payload: &str,
) -> Option<String> {
    let url = resolve_claude_url(&config.gateway_base_url);
    let body = json!({
        "model": model_id,
        "max_tokens": 1024,
        "stream": false,
        "system": system_instruction,
        "messages": [
            { "role": "user", "content": user_payload }
        ]
    });

    let response = client
        .post(&url)
        .timeout(Duration::from_secs(ENHANCER_TIMEOUT_SECS))
        .header("x-api-key", config.api_key.trim())
        .header("anthropic-version", ANTHROPIC_VERSION)
        .json(&body)
        .send()
        .await
        .ok()?;

    if !response.status().is_success() {
        return None;
    }

    let payload: serde_json::Value = response.json().await.ok()?;
    let blocks = payload.get("content")?.as_array()?;
    let combined: String = blocks
        .iter()
        .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
        .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
        .collect::<Vec<_>>()
        .join("");
    if combined.is_empty() {
        None
    } else {
        Some(combined)
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;
    use crate::models::{default_presets, MessageRole};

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

        let presets = default_presets();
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

        // Verify strict 4-layer ordering in system_prompt
        let idx_l1 = compiled
            .system_prompt
            .find("[LAYER 1: IMMUTABLE HARNESS PROTOCOL")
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

        // Layer 1 enforces <think>, artifacts, grounding, ego_browser batching, SSH inspect-before-mutate, HITL redlines
        assert!(compiled.system_prompt.contains("<think>...</think>"));
        assert!(compiled.system_prompt.contains("Standalone Artifact Convention"));
        assert!(compiled.system_prompt.contains("ego_browser"));
        assert!(compiled.system_prompt.contains("SSH Inspect-Before-Mutate"));
        assert!(compiled.system_prompt.contains("HITL"));

        // Selective disclosure: code-review has no browser tool and enable_browser=false
        assert!(!compiled
            .system_prompt
            .contains("Disclosed Tools (on-demand only):"));

        // Layer 4: rolling summary prepended, muted message excluded, attachment index + raw attachments preserved
        assert_eq!(compiled.messages.len(), 3);
        assert_eq!(compiled.messages[0].role, "system");
        assert!(compiled.messages[0]
            .content
            .contains("Earlier we agreed on SQLite WAL mode."));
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

        // Token budget accounts for all layers and muted savings
        assert!(compiled.budget.system_protocol_tokens > 0);
        assert!(compiled.budget.global_rules_tokens > 0);
        assert!(compiled.budget.preset_tokens > 0);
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
            RagDoc {
                id: "doc-wal".to_string(),
                source: "docs/sqlite.md".to_string(),
                content: "SQLite WAL allows concurrent readers during a write transaction."
                    .to_string(),
                tokens: 20,
                score: 0.95,
                vec: vec![1.0, 0.0],
            },
            RagDoc {
                id: "doc-wal-dup".to_string(),
                source: "docs/sqlite-copy.md".to_string(),
                content: "SQLite WAL allows concurrent readers during a write transaction."
                    .to_string(),
                tokens: 20,
                score: 0.90,
                vec: vec![1.0, 0.0],
            },
            RagDoc {
                id: "doc-fk".to_string(),
                source: "docs/schema.md".to_string(),
                content: "PRAGMA foreign_keys = ON enforces cascading deletes.".to_string(),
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
        assert_eq!(compiled.messages[0].role, "system");
        assert!(compiled.messages[0]
            .content
            .contains("[LAYER 4: ROLLING CONTEXT SUMMARY]"));
        assert_eq!(compiled.messages[1].role, "system");
        assert!(compiled.messages[1].content.contains("[L4:RAG]"));
        assert!(compiled.messages[1].content.contains("doc-wal"));
        assert!(compiled.messages[1].content.contains("doc-fk"));
        assert!(compiled.budget.rag_tokens > 0);
        assert_eq!(compiled.budget.offloaded_refs_count, 3);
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

    #[test]
    fn enhance_prompt_local_has_all_four_sections() {
        let presets = default_presets();
        let browser_preset = presets
            .iter()
            .find(|p| p.id == "browser-research")
            .expect("browser preset");

        let resp =
            enhance_prompt_local("Compare pricing of top 3 vector DBs", Some(browser_preset));
        assert!(!resp.used_gateway);
        assert!(resp.enhanced_prompt.contains("## Context"));
        assert!(resp.enhanced_prompt.contains("## Goal"));
        assert!(resp.enhanced_prompt.contains("## Constraints"));
        assert!(resp.enhanced_prompt.contains("## Expected Output"));
        assert!(resp
            .enhanced_prompt
            .contains("Compare pricing of top 3 vector DBs"));
        assert!(resp.enhanced_prompt.contains("human approval"));
    }

    #[tokio::test]
    async fn enhance_prompt_via_gateway_falls_back_when_unconfigured_or_unreachable() {
        let client = reqwest::Client::new();
        let config = GlobalConfig {
            api_key: String::new(),
            ..Default::default()
        };

        // Empty API key -> immediate local fallback
        let local_resp = enhance_prompt_via_gateway(&client, &config, "Write a SQLite index", None)
            .await
            .expect("fallback succeeds");
        assert!(!local_resp.used_gateway);
        assert!(local_resp.enhanced_prompt.contains("## Goal"));

        // Unreachable gateway -> graceful local fallback
        let unreachable_config = GlobalConfig {
            api_key: "sk-test".to_string(),
            gateway_base_url: "http://127.0.0.1:9".to_string(),
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        };
        let unreachable_resp = enhance_prompt_via_gateway(
            &client,
            &unreachable_config,
            "Write a SQLite index",
            None,
        )
        .await
        .expect("fallback on network error");
        assert!(!unreachable_resp.used_gateway);
        assert!(unreachable_resp
            .enhanced_prompt
            .contains("Write a SQLite index"));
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

        let client = reqwest::Client::new();
        let config = GlobalConfig {
            gateway_base_url: format!("http://{addr}/v1"),
            api_key: "sk-live-test".to_string(),
            default_model: "gpt-4.1".to_string(),
            ..Default::default()
        };

        let resp = enhance_prompt_via_gateway(&client, &config, "refine this", None)
            .await
            .expect("gateway enhance");
        assert!(resp.used_gateway);
        assert!(resp.enhanced_prompt.contains("Refined goal"));
        server.await.expect("server join");
    }
}

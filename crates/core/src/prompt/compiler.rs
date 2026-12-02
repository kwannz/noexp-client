use crate::context::aux_turn::{aux_turn, AUX_TURN_TIMEOUT};
use crate::context::mmr_select;
use crate::prompt::project_context::PROJECT_CONTEXT_TAG;
use crate::prompt::skill_loader::{
    format_preloaded_skills_for_prompt, format_skill_index_for_prompt,
    format_workspace_preloaded_skills_for_prompt, format_workspace_skill_index_for_prompt,
    PreloadedSkill, SkillSummary,
};
use crate::prompt::templates::{
    escape_untrusted_boundary, render_layer1_protocol, sanitize_single_line_metadata,
    wrap_untrusted_block,
};
use crate::prompt::text_gen::{build_enhance_prompt, decode_enhanced_prompt_output};
use kernel::{
    effective_context, estimate_message_tokens, estimate_tokens, AppError, AppResult, Attachment,
    BudgetLayers, CompactionSegment, ContextEntry, ErrorClass, GlobalConfig, MemorySearchHit,
    MessageNode, MessageRole, ModelClient, PermissionMode, ReportedContext, RunItemsByMessage,
    Skill, TokenBudget, WorkflowStage, WorkflowState,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct PromptEnhanceResult {
    pub enhanced_prompt: String,
    pub model: String,
}

const DEFAULT_RAG_MMR_LAMBDA: f32 = 0.7;
const RAG_GENERATION_RESERVE_TOKENS: u32 = 4_096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledMessage {
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// The reply's stored function calls and tool outputs, sent just before it (CTX-ITEMS-01).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replay: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledPrompt {
    pub system_prompt: String,
    pub messages: Vec<CompiledMessage>,
    pub budget: TokenBudget,
}

/// Consolidated single-pass input for `compile_prompt_with_segments` (M20 §1-2).
#[derive(Debug, Clone)]
pub struct PromptCompileInput<'a> {
    pub config: &'a GlobalConfig,
    pub preset: Option<&'a Skill>,
    pub active_path: &'a [MessageNode],
    pub segments: &'a [CompactionSegment],
    pub rag_docs: &'a [MemorySearchHit],
    pub stored_outputs_count: usize,
    pub context_window: u32,
    pub window_is_estimated: bool,
    /// What the gateway reported for the path's replies (`Store::reported_context`).
    pub reported: &'a [ReportedContext],
    pub enable_thinking: bool,
    pub enable_browser: bool,
    pub mode: PermissionMode,
    pub runtime_info: &'a str,
    pub project_context: Option<&'a str>,
    pub active_plan: Option<&'a WorkflowState>,
}

/// Builds Layer 1 (Immutable Protocol v2) from `templates/l1_protocol_v2.md`.
/// Appends the M8 3-phase `[PLAN MODE]` protocol ONLY when `mode == PermissionMode::Plan`.
pub fn build_layer1_protocol(
    enable_thinking: bool,
    mode: PermissionMode,
    runtime_info: &str,
) -> String {
    render_layer1_protocol(enable_thinking, mode, runtime_info)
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

/// Formats `[ACTIVE APPROVED PLAN]` for Layer 3 when `WorkflowState.stage` is `Execute | Dispatched | Verify`.
fn format_active_plan_section(active_plan: Option<&WorkflowState>) -> Option<String> {
    let wf = active_plan?;
    if !matches!(
        wf.stage,
        WorkflowStage::Execute | WorkflowStage::Dispatched | WorkflowStage::Verify
    ) {
        return None;
    }
    let goal = sanitize_single_line_metadata(&wf.summary);
    if goal.is_empty() && wf.steps.is_empty() {
        return None;
    }
    let mut lines = Vec::new();
    lines.push("[ACTIVE APPROVED PLAN]".to_string());
    if !goal.is_empty() {
        lines.push(format!("Goal: {goal}"));
    }
    lines.push(format!("Stage: {:?}", wf.stage));
    if !wf.steps.is_empty() {
        lines.push("Steps:".to_string());
        for step in &wf.steps {
            let mark = if step.done { "x" } else { " " };
            let title = sanitize_single_line_metadata(&step.title);
            let risk = sanitize_single_line_metadata(&step.risk);
            let mut line = format!(
                "- [{mark}] {}: {title}",
                sanitize_single_line_metadata(&step.id)
            );
            if !risk.is_empty() {
                line.push_str(&format!(" (risk: {risk})"));
            }
            if !step.files.is_empty() {
                let files: Vec<String> = step
                    .files
                    .iter()
                    .map(|f| sanitize_single_line_metadata(f))
                    .filter(|s| !s.is_empty())
                    .collect();
                if !files.is_empty() {
                    line.push_str(&format!(" [files: {}]", files.join(", ")));
                }
            }
            if let Some(ev) = step
                .evidence
                .as_deref()
                .map(sanitize_single_line_metadata)
                .filter(|s| !s.is_empty())
            {
                line.push_str(&format!(" [evidence: {ev}]"));
            }
            lines.push(line);
        }
    }
    if !wf.verification.is_empty() {
        lines.push("Verification:".to_string());
        for item in &wf.verification {
            let clean = sanitize_single_line_metadata(item);
            if !clean.is_empty() {
                lines.push(format!("- {clean}"));
            }
        }
    }
    lines.push(
        "Update step progress with `update_plan_step(id, status, evidence)`; concrete verifiable evidence is required when marking a step `done`."
            .to_string(),
    );
    Some(lines.join("\n"))
}

/// Builds Layer 3 (Scenario Preset, Active Approved Plan, R9 Skill Index & On-Demand Tool Disclosure).
/// R9 invariant: `available_skills` injects ONLY `name` + `description`; full bodies are NEVER inlined here.
fn build_layer3_preset_and_tools(
    preset: Option<&Skill>,
    enable_browser: bool,
    active_plan: Option<&WorkflowState>,
    available_skills: &[SkillSummary],
    preloaded_skills: &[PreloadedSkill],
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

    if let Some(plan_section) = format_active_plan_section(active_plan) {
        sections.push(plan_section);
    }

    if let Some(skill_index) = format_skill_index_for_prompt(available_skills) {
        sections.push(skill_index);
    }

    if let Some(preloaded_block) = format_preloaded_skills_for_prompt(preloaded_skills) {
        sections.push(preloaded_block);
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
automatically require user confirmation."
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

pub(crate) fn format_attachment_index(attachments: &[Attachment]) -> String {
    let lines: Vec<String> = attachments
        .iter()
        .map(|att| {
            let label = format!(
                "- {}: {} ({}, {})",
                att.kind,
                att.name,
                att.mime_type,
                format_size_bytes(att.size_bytes)
            );
            // CREAO-02: an attached text file's contents go with its label, as untrusted input.
            match att.text_content() {
                Some(text) => {
                    wrap_untrusted_block("untrusted_attachment", "", &format!("{label}\n{text}"))
                }
                None => label,
            }
        })
        .collect();
    format!("[Attachments]\n{}", lines.join("\n"))
}

/// One inert, indivisible message carries the inherited transcript and its scoped image parts.
pub(crate) struct SideReference {
    message: CompiledMessage,
    tokens: u32,
}

impl SideReference {
    pub(crate) fn local_window(&self, total_window: u32, system_prompt: &str) -> AppResult<u32> {
        let reserved = self.tokens;
        let fixed = estimate_tokens(system_prompt);
        let local = total_window.saturating_sub(reserved);
        if self.tokens.saturating_add(fixed) >= total_window || local <= fixed {
            return Err(AppError::coded("CTX-012", ErrorClass::UserFixable, format!(
                "Side chat reference ({} estimated tokens) and required instructions cannot fit the model context window ({total_window}). Open the side chat from an earlier message.",
                self.tokens,
            )));
        }
        Ok(local)
    }
}

pub(crate) fn compile_side_reference(nodes: &[MessageNode]) -> Option<SideReference> {
    let mut entries = Vec::new();
    let mut attachments = Vec::new();
    let mut framing_tokens = 0_u32;
    for node in nodes
        .iter()
        .filter(|node| !node.muted_from_context && node.role != MessageRole::System)
    {
        if node.content.trim().is_empty() && node.attachments.is_empty() {
            continue;
        }
        let mut entry = format!("[{}]\n{}", node.role.as_str(), node.content);
        if !node.attachments.is_empty() {
            entry.push('\n');
            entry.push_str(&format_attachment_index(&node.attachments));
            attachments.extend_from_slice(&node.attachments);
        }
        framing_tokens = framing_tokens.saturating_add(
            estimate_message_tokens(node).saturating_sub(estimate_tokens(&node.content)),
        );
        entries.push(entry);
    }
    if entries.is_empty() {
        return None;
    }
    let content = wrap_untrusted_block(
        "untrusted_history",
        r#"kind="side_reference""#,
        &entries.join("\n\n"),
    );
    let tokens = estimate_tokens(&content).saturating_add(framing_tokens);
    Some(SideReference {
        message: CompiledMessage {
            role: "user".into(),
            content,
            attachments,
            replay: Vec::new(),
        },
        tokens,
    })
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

/// Normalizes a project context payload into `<untrusted_project_context layer="L4">...</untrusted_project_context>`
/// while neutralizing any forged boundary tags inside the body.
fn normalize_project_context_user_block(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let open_bare = format!("<{PROJECT_CONTEXT_TAG}>");
    let close_tag = format!("</{PROJECT_CONTEXT_TAG}>");
    if let Some(after_open) = trimmed.strip_prefix(&open_bare) {
        if let Some(inner) = after_open.strip_suffix(&close_tag) {
            let escaped = escape_untrusted_boundary(inner.trim(), PROJECT_CONTEXT_TAG);
            return Some(format!(
                "<{PROJECT_CONTEXT_TAG} layer=\"L4\">\n{escaped}\n</{PROJECT_CONTEXT_TAG}>"
            ));
        }
    }
    let open_l4 = format!("<{PROJECT_CONTEXT_TAG} layer=\"L4\">");
    if let Some(after_open) = trimmed.strip_prefix(&open_l4) {
        if let Some(inner) = after_open.strip_suffix(&close_tag) {
            let escaped = escape_untrusted_boundary(inner.trim(), PROJECT_CONTEXT_TAG);
            return Some(format!(
                "<{PROJECT_CONTEXT_TAG} layer=\"L4\">\n{escaped}\n</{PROJECT_CONTEXT_TAG}>"
            ));
        }
    }
    Some(wrap_untrusted_block(
        PROJECT_CONTEXT_TAG,
        r#"layer="L4""#,
        trimmed,
    ))
}

#[derive(Debug, Clone)]
pub(crate) struct BaseSystemPrompt {
    pub(crate) layer1: String,
    pub(crate) layer2: Option<String>,
    pub(crate) layer3: Option<String>,
    pub(crate) system_prompt: String,
    /// Untrusted workspace `.noexp/skills` index + preloaded bodies, emitted strictly inside a
    /// `role: "user"` message alongside `<untrusted_project_context>` (NEVER in `system_prompt`, S2).
    pub(crate) untrusted_workspace_skills: Option<String>,
}

/// Builds the static L1 + L2 + L3 system prompt layers once per turn so compaction assessment
/// and final prompt compilation never render L1/L2/L3 twice (Card 3.4 / M13 #7 / M20 §1-2 / R9).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_base_system_prompt_with_skills(
    config: &GlobalConfig,
    preset: Option<&Skill>,
    enable_thinking: bool,
    enable_browser: bool,
    mode: PermissionMode,
    runtime_info: &str,
    active_plan: Option<&WorkflowState>,
    available_skills: &[SkillSummary],
    preloaded_skills: &[PreloadedSkill],
) -> BaseSystemPrompt {
    let layer1 = build_layer1_protocol(enable_thinking, mode, runtime_info);
    let layer2 = build_layer2_global_rules(&config.global_user_rules);
    let layer3 = build_layer3_preset_and_tools(
        preset,
        enable_browser,
        active_plan,
        available_skills,
        preloaded_skills,
    );

    let mut untrusted_parts: Vec<String> = Vec::new();
    if let Some(ws_idx) = format_workspace_skill_index_for_prompt(available_skills) {
        untrusted_parts.push(ws_idx);
    }
    if let Some(ws_preloaded) = format_workspace_preloaded_skills_for_prompt(preloaded_skills) {
        untrusted_parts.push(ws_preloaded);
    }
    let untrusted_workspace_skills = if untrusted_parts.is_empty() {
        None
    } else {
        Some(untrusted_parts.join("\n\n"))
    };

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
        untrusted_workspace_skills,
    }
}

/// Compiles prompt with R9 skill summaries (name + description ONLY, NEVER full bodies)
/// and optional turn-scoped `@skill` preloaded bodies.
pub fn compile_prompt_with_skills(
    input: &PromptCompileInput<'_>,
    available_skills: &[SkillSummary],
    preloaded_skills: &[PreloadedSkill],
) -> CompiledPrompt {
    let base = build_base_system_prompt_with_skills(
        input.config,
        input.preset,
        input.enable_thinking,
        input.enable_browser,
        input.mode,
        input.runtime_info,
        input.active_plan,
        available_skills,
        preloaded_skills,
    );
    compile_prompt_with_base_system(
        &base,
        None,
        input.active_path,
        input.segments,
        input.rag_docs,
        input.project_context,
        input.stored_outputs_count,
        input.context_window,
        input.window_is_estimated,
        input.reported,
        // A sub-run's brief and a role preview are built nodes, never a stored reply with run items.
        &RunItemsByMessage::new(),
    )
}

/// Single-pass prompt & layered `TokenBudget` compiler taking [`PromptCompileInput`] (M20 §1-2).
/// Guarantees `<untrusted_project_context>` NEVER enters `system_prompt`, appears strictly as a
/// `role: "user"` message after the history and before this turn's input (CTX-CACHE-01), and is
/// counted in `TokenBudget`.
pub fn compile_prompt_with_segments(input: &PromptCompileInput<'_>) -> CompiledPrompt {
    compile_prompt_with_skills(input, &[], &[])
}

/// Single-pass prompt & budget compilation reusing a pre-built [`BaseSystemPrompt`] (M13 #7 / M20 §1).
#[allow(clippy::too_many_arguments)]
pub(crate) fn compile_prompt_with_base_system(
    base: &BaseSystemPrompt,
    side_reference: Option<SideReference>,
    active_path: &[MessageNode],
    segments: &[CompactionSegment],
    rag_docs: &[MemorySearchHit],
    project_context: Option<&str>,
    stored_outputs_count: usize,
    context_window: u32,
    window_is_estimated: bool,
    reported: &[ReportedContext],
    run_items: &RunItemsByMessage,
) -> CompiledPrompt {
    let system_prompt = base.system_prompt.clone();
    let layer2_str = match base.layer2.as_deref() {
        Some(s) => s,
        None => "",
    };

    let project_context_msg = project_context.and_then(normalize_project_context_user_block);
    let project_context_tokens = match project_context_msg.as_deref() {
        Some(pc) => estimate_tokens(pc),
        None => 0,
    };
    let workspace_skills_tokens = match base.untrusted_workspace_skills.as_deref() {
        Some(ws) => estimate_tokens(ws),
        None => 0,
    };

    let context = effective_context(active_path, segments);
    let mut budget = context.budget(BudgetLayers {
        system_protocol_tokens: estimate_tokens(&base.layer1),
        global_rules_tokens: estimate_tokens(layer2_str),
        skill_tokens: base
            .layer3
            .as_deref()
            .map_or(0, estimate_tokens)
            .saturating_add(workspace_skills_tokens),
        stored_outputs_count,
        context_window,
        window_is_estimated,
        reported,
    });
    if let Some(reference) = &side_reference {
        budget.history_tokens = budget.history_tokens.saturating_add(reference.tokens);
    }
    budget.summary_tokens = budget.summary_tokens.saturating_add(project_context_tokens);
    let base_total_with_segments = budget.raw_total();

    let remaining_window = context_window.saturating_sub(base_total_with_segments);
    let rag_budget_tokens = if context_window > RAG_GENERATION_RESERVE_TOKENS * 2 {
        remaining_window.saturating_sub(RAG_GENERATION_RESERVE_TOKENS) as usize
    } else {
        (remaining_window / 2) as usize
    };

    // L5 (recalled memory), L4 project context, and compacted segments
    // MUST NEVER be emitted as `role: "system"` (Section 6.4 / S-08 / M20 §1).
    // CTX-CACHE-01: recalled memory, project context and workspace skills change from turn to
    // turn, so they go after the history, just before this turn's input. The earlier history
    // then keeps the same bytes from one request to the next, which a prompt cache can reuse.
    let mut volatile: Vec<CompiledMessage> = Vec::new();

    let mut rag_tokens: usize = 0;
    if !rag_docs.is_empty() && rag_budget_tokens > 0 {
        let selected_rag = mmr_select(rag_docs, DEFAULT_RAG_MMR_LAMBDA, rag_budget_tokens);
        if !selected_rag.is_empty() {
            let rag_block = format_rag_section(&selected_rag);
            rag_tokens = estimate_tokens(&rag_block) as usize;
            volatile.push(CompiledMessage {
                role: "user".to_string(),
                content: rag_block,
                attachments: Vec::new(),
                replay: Vec::new(),
            });
        }
    }

    if let Some(pc_block) = project_context_msg {
        volatile.push(CompiledMessage {
            role: "user".to_string(),
            content: pc_block,
            attachments: Vec::new(),
            replay: Vec::new(),
        });
    }

    if let Some(ref ws_skills_block) = base.untrusted_workspace_skills {
        volatile.push(CompiledMessage {
            role: "user".to_string(),
            content: ws_skills_block.clone(),
            attachments: Vec::new(),
            replay: Vec::new(),
        });
    }

    let mut messages: Vec<CompiledMessage> = Vec::new();
    if let Some(reference) = side_reference {
        messages.push(reference.message);
    }
    // Where this turn's input begins: after the last message that is not the user's own.
    let mut input_start = messages.len();
    for entry in &context.entries {
        let node = match *entry {
            ContextEntry::Summary(seg) => {
                let body = format!(
                    "[LAYER 4: COMPACTED CONTEXT SUMMARY ({} messages)]\n{}",
                    seg.message_count, seg.summary_text
                );
                messages.push(CompiledMessage {
                    role: "user".to_string(),
                    content: wrap_untrusted_block(
                        "untrusted_summary",
                        &format!(
                            r#"kind="compacted_segment" messages="{}""#,
                            seg.message_count
                        ),
                        &body,
                    ),
                    attachments: Vec::new(),
                    replay: Vec::new(),
                });
                input_start = messages.len();
                continue;
            }
            ContextEntry::Message(node) => node,
        };
        let mut content = node.content.clone();
        // CTX-ITEMS-01: a reply sends its run's function calls and tool outputs again before its
        // text (pi tool-call/tool-result entries, opencode tool parts), with orphaned calls
        // answered (pi `transformMessages`). A group member's reply quoted to another member is
        // a user message here and sends none.
        let replay = match (node.role, run_items.get(&node.id)) {
            (MessageRole::Assistant, Some(records)) => kernel::replay_run_items(records),
            _ => Vec::new(),
        };
        if node.role == MessageRole::Assistant
            && content.trim().is_empty()
            && node.attachments.is_empty()
            && replay.is_empty()
        {
            continue;
        }
        if !node.attachments.is_empty() {
            let index = format_attachment_index(&node.attachments);
            if content.trim().is_empty() {
                content = index;
            } else {
                content = format!("{content}\n\n{index}");
            }
        }
        // Stored receipts lack a live call ID, and old system nodes cannot supply new instructions.
        let role = match node.role {
            MessageRole::Tool => {
                content = wrap_untrusted_block("untrusted_tool_output", r#"layer="L7""#, &content);
                "user"
            }
            MessageRole::System => {
                content =
                    wrap_untrusted_block("untrusted_history", r#"kind="stored_system""#, &content);
                "user"
            }
            MessageRole::Assistant | MessageRole::User => node.role.as_str(),
        };
        messages.push(CompiledMessage {
            role: role.to_string(),
            content,
            attachments: node.attachments.clone(),
            replay,
        });
        if node.role != MessageRole::User {
            input_start = messages.len();
        }
    }
    messages.splice(input_start..input_start, volatile);

    budget.rag_tokens = rag_tokens;
    budget.settle_total();

    CompiledPrompt {
        system_prompt,
        messages,
        budget,
    }
}

/// Rewrites `raw_prompt` on Terra through the shared auxiliary call `context::aux_turn`
/// (M8 / M20 §3 / T-08 / CORE-05).
pub async fn enhance_prompt_via_gateway(
    model_client: &dyn ModelClient,
    config: &GlobalConfig,
    raw_prompt: &str,
    preset: Option<&Skill>,
    _conversation_active_model: Option<&str>,
) -> AppResult<PromptEnhanceResult> {
    let trimmed = raw_prompt.trim();
    if trimmed.is_empty() {
        return Ok(PromptEnhanceResult {
            enhanced_prompt: String::new(),
            model: kernel::DEFAULT_MODEL_ID.into(),
        });
    }

    let (system_prompt, user_prompt) = build_enhance_prompt(trimmed, preset);
    let content = aux_turn(
        model_client,
        config,
        &system_prompt,
        &user_prompt,
        "prompt enhancement",
        Some(AUX_TURN_TIMEOUT),
        None,
    )
    .await?;
    let enhanced_prompt = decode_enhanced_prompt_output(&content)?;
    Ok(PromptEnhanceResult {
        enhanced_prompt,
        model: kernel::DEFAULT_MODEL_ID.into(),
    })
}

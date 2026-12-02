use std::collections::{HashMap, HashSet};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use kernel::{
    estimate_message_tokens, estimate_tokens, AppError, AppResult,
    Attachment, CompactionLevel, CompactionSegment, ErrorClass, GlobalConfig, MemorySearchHit,
    MessageNode, MessageRole, ModelClient, ModelStreamRequest, PermissionMode,
    Skill, TokenBudget, WorkflowStage, WorkflowState,
};
use crate::context::{calculate_token_budget_with_extras, mmr_select};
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
use crate::prompt::text_gen::{
    build_enhance_prompt, decode_enhanced_prompt_output,
};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)] #[serde(rename_all = "camelCase")]
pub struct PromptEnhanceResult { pub enhanced_prompt: String, pub model: String }

const DEFAULT_RAG_MMR_LAMBDA: f32 = 0.7;
const RAG_GENERATION_RESERVE_TOKENS: u32 = 4_096;
const ENHANCE_PROMPT_TIMEOUT: Duration = Duration::from_secs(20);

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

/// Consolidated single-pass input for `compile_prompt_with_segments` (M20 §1-2).
#[derive(Debug, Clone)]
pub struct PromptCompileInput<'a> {
    pub config: &'a GlobalConfig,
    pub preset: Option<&'a Skill>,
    pub rolling_summary: Option<&'a str>,
    pub active_path: &'a [MessageNode],
    pub segments: &'a [CompactionSegment],
    pub rag_docs: &'a [MemorySearchHit],
    pub stored_outputs_count: usize,
    pub context_window: u32,
    pub calibration_factor: f64,
    pub window_is_estimated: bool,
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

/// Formats `[ACTIVE APPROVED PLAN]` for Layer 3 when `WorkflowState.stage` is `Execute | Verify`.
fn format_active_plan_section(active_plan: Option<&WorkflowState>) -> Option<String> {
    let wf = active_plan?;
    if !matches!(wf.stage, WorkflowStage::Execute | WorkflowStage::Verify) {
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
            let mut line = format!("- [{mark}] {}: {title}", sanitize_single_line_metadata(&step.id));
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
            if let Some(ev) = step.evidence.as_deref().map(sanitize_single_line_metadata).filter(|s| !s.is_empty()) {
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

/// One inert, indivisible message carries the inherited transcript and its scoped image parts.
pub(crate) struct SideReference {
    message: CompiledMessage,
    tokens: u32,
}

impl SideReference {
    pub(crate) fn local_window(&self, total_window: u32, system_prompt: &str, calibration: f64) -> AppResult<u32> {
        let reserved = kernel::calibrated_tokens(self.tokens, calibration);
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
    for node in nodes.iter().filter(|node| !node.muted_from_context && node.role != MessageRole::System) {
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
    let content = wrap_untrusted_block("untrusted_history", r#"kind="side_reference""#, &entries.join("\n\n"));
    let tokens = estimate_tokens(&content).saturating_add(framing_tokens);
    Some(SideReference { message: CompiledMessage { role: "user".into(), content, attachments }, tokens })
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
    Some(wrap_untrusted_block(PROJECT_CONTEXT_TAG, r#"layer="L4""#, trimmed))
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

/// Compiles the final prompt payload and layered `TokenBudget` with recalled memories.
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
    let input = PromptCompileInput {
        config,
        preset,
        rolling_summary,
        active_path,
        segments: &[],
        rag_docs,
        stored_outputs_count,
        context_window,
        calibration_factor: 1.0,
        window_is_estimated: false,
        enable_thinking,
        enable_browser,
        mode: config.default_permission_mode,
        runtime_info: "",
        project_context: None,
        active_plan: None,
    };
    compile_prompt_with_segments(&input)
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
        input.rolling_summary,
        None,
        input.active_path,
        input.segments,
        input.rag_docs,
        input.project_context,
        input.stored_outputs_count,
        input.context_window,
        input.calibration_factor,
        input.window_is_estimated,
    )
}

/// Single-pass prompt & layered `TokenBudget` compiler taking [`PromptCompileInput`] (M20 §1-2).
/// Guarantees `<untrusted_project_context>` NEVER enters `system_prompt`, appears strictly as a
/// `role: "user"` message after L4/L5 blocks and before history, and is counted in `TokenBudget`.
pub fn compile_prompt_with_segments(input: &PromptCompileInput<'_>) -> CompiledPrompt {
    compile_prompt_with_skills(input, &[], &[])
}

/// Single-pass prompt & budget compilation reusing a pre-built [`BaseSystemPrompt`] (M13 #7 / M20 §1).
#[allow(clippy::too_many_arguments)]
pub(crate) fn compile_prompt_with_base_system(
    base: &BaseSystemPrompt,
    rolling_summary: Option<&str>,
    side_reference: Option<SideReference>,
    active_path: &[MessageNode],
    segments: &[CompactionSegment],
    rag_docs: &[MemorySearchHit],
    project_context: Option<&str>,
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
    let project_context_msg = project_context.and_then(normalize_project_context_user_block);
    let project_context_tokens = match project_context_msg.as_deref() {
        Some(pc) => estimate_tokens(pc),
        None => 0,
    };
    let workspace_skills_tokens = match base.untrusted_workspace_skills.as_deref() {
        Some(ws) => estimate_tokens(ws),
        None => 0,
    };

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
    if let Some(reference) = &side_reference {
        budget.history_tokens = budget.history_tokens.saturating_add(reference.tokens);
    }
    budget.skill_tokens = budget
        .skill_tokens
        .saturating_add(workspace_skills_tokens);
    budget.summary_tokens = budget
        .summary_tokens
        .saturating_add(summary_segment_tokens)
        .saturating_add(project_context_tokens);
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

    // L4 (rolling summary), L5 (recalled memory), L4 project context, and compacted segments
    // MUST NEVER be emitted as `role: "system"` (Section 6.4 / S-08 / M20 §1).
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

    if let Some(pc_block) = project_context_msg {
        messages.push(CompiledMessage {
            role: "user".to_string(),
            content: pc_block,
            attachments: Vec::new(),
        });
    }

    if let Some(ref ws_skills_block) = base.untrusted_workspace_skills {
        messages.push(CompiledMessage {
            role: "user".to_string(),
            content: ws_skills_block.clone(),
            attachments: Vec::new(),
        });
    }

    if let Some(reference) = side_reference {
        messages.push(reference.message);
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
                content = wrap_untrusted_block("untrusted_history", r#"kind="stored_system""#, &content);
                "user"
            }
            MessageRole::Assistant | MessageRole::User => node.role.as_str(),
        };
        messages.push(CompiledMessage {
            role: role.to_string(),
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
    budget.total_context_tokens = kernel::calibrated_tokens(raw_total, calibration_factor);
    budget.utilization_pct = kernel::context_utilization_pct(budget.total_context_tokens, context_window);

    CompiledPrompt {
        system_prompt,
        messages,
        budget,
    }
}

/// Calls the configured model gateway via the single `ModelClient::stream_turn` entry to
/// rewrite `raw_prompt` on Terra (M8 / M20 §3 / T-08).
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

    if config.api_key.trim().is_empty()
    {
        return Err(AppError::coded(
            "NET-030",
            ErrorClass::UserFixable,
            "Gateway URL and API key must be configured before enhancing prompts.",
        ));
    }

    let (system_prompt, user_prompt) = build_enhance_prompt(trimmed, preset);
    let (_cancel_tx, mut cancel_rx) = watch::channel(false);
    let req = ModelStreamRequest::auxiliary(config, &system_prompt, &user_prompt);

    let attempt = match tokio::time::timeout(
        ENHANCE_PROMPT_TIMEOUT,
        model_client.stream_turn(req, &mut cancel_rx, &|_, _| {}),
    )
    .await
    {
        Ok(res) => res,
        Err(_) => {
            return Err(AppError::coded(
                "NET-031",
                ErrorClass::Transient,
                format!(
                    "Prompt enhancement request timed out after {}s",
                    ENHANCE_PROMPT_TIMEOUT.as_secs()
                ),
            ));
        }
    };

    let output = attempt.map_err(|attempt_err| match attempt_err.upstream_response_class {
        Some(class) => AppError::coded(
            "NET-032",
            class,
            format!("Prompt enhancement failed: {}", attempt_err.error),
        ),
        None => AppError::coded(
            "NET-031",
            ErrorClass::Transient,
            format!("Prompt enhancement request failed: {}", attempt_err.error),
        ),
    })?;

    let enhanced_prompt = decode_enhanced_prompt_output(&output.content)?;
    Ok(PromptEnhanceResult {
        enhanced_prompt,
        model: kernel::DEFAULT_MODEL_ID.into(),
    })
}

//! Workspace tool mounting, execution, and Grounding Trio hooks for `RunEngine`
//! and delegated sub-runs. Keeps `runner.rs` well under the 1,000-line ceiling (Rule 10).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::sync::watch;

use kernel::{
    AppError, AppResult, BrowserDriver, CapabilityKind, ComputerDriver, Conversation, EventSink, GlobalConfig, MessageNode,
    ModelSpec, PermissionMode, ReasoningEffort, RunPhase, Skill, Store, ToolCallRequest,
    WorkflowStage, WorkflowState, WorkspaceHost,
};

use crate::guard::mode_policy::{mode_allows, ModeCapability};
use crate::guard::grounding::RunGroundingLedger;
use crate::prompt::project_context::build_project_context_block;
use crate::prompt::skill_loader::{
    execute_load_skill, load_unified_skills, preload_skills_for_turn, LoadSkillArgs,
    LoadSkillContext, PreloadedSkill, SkillSource, SkillSummary,
};
use crate::prompt::compiler::{build_base_system_prompt_with_skills, BaseSystemPrompt};
use crate::prompt::templates::format_runtime_info;
use crate::prompt::{compile_prompt_with_segments, CompiledPrompt, PromptCompileInput};
use crate::run::events::{emit_app_error, emit_attempt_reset, emit_phase, RunTraceRecorder};
use crate::run::finalize::PartialOutputBuffer;
use crate::run::grounding_gate::audit_completion_claims_with_mode;
use crate::run::hooks::{
    run_post_turn_hooks, HookExecutionContext,
};
use crate::run::memory_recall::{
    compute_active_tool_flags, record_untrusted_snippet, UntrustedCorpusRegistry,
};
use crate::run::runner::{PreparedRun, RunEngine};
use crate::tools::browser_ssh::ToolExecOutcome;
use crate::tools::computer_tools::{computer_tool_specs, COMPUTER_SCREENSHOT_TOOL_NAME};
use crate::tools::delegate::BuiltInRole;
use crate::tools::plan_tools::{execute_plan_tool, plan_tool_specs};
use crate::tools::plugin_tool::PluginToolSnapshot;
use crate::tools::spec::{
    active_tool_specs_for_run, load_skill_tool_spec, response_tools,
    workspace_tool_specs, ActiveToolFlags, ToolSpec,
};
use crate::tools::SshManager;

pub(crate) type RunLedgerRegistry = Arc<Mutex<HashMap<String, Arc<Mutex<RunGroundingLedger>>>>>;

/// RAII guard that removes a run's shared `RunGroundingLedger` entry when the run exits.
pub(crate) struct RunLedgerGuard {
    ledgers: RunLedgerRegistry,
    run_id: String,
}

impl Drop for RunLedgerGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.ledgers.lock() {
            guard.remove(&self.run_id);
        }
    }
}

/// Registers a root run's `RunGroundingLedger` so delegated sub-runs can share receipts
/// and enforce Read-Before-Edit against the exact same ledger.
pub(crate) fn register_run_ledger(
    ledgers: &RunLedgerRegistry,
    run_id: &str,
    ledger: &Arc<Mutex<RunGroundingLedger>>,
) -> RunLedgerGuard {
    let mut guard = ledgers
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.insert(run_id.to_string(), Arc::clone(ledger));
    RunLedgerGuard {
        ledgers: Arc::clone(ledgers),
        run_id: run_id.to_string(),
    }
}

/// Looks up the parent run's shared `RunGroundingLedger` (or creates a standalone one
/// when `execute_sub_run` is invoked directly without an active parent run).
pub(crate) fn lookup_or_create_run_ledger(
    ledgers: &RunLedgerRegistry,
    parent_run_id: &str,
) -> Arc<Mutex<RunGroundingLedger>> {
    let guard = ledgers
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard
        .get(parent_run_id)
        .cloned()
        .unwrap_or_else(|| Arc::new(Mutex::new(RunGroundingLedger::new())))
}

/// Builds single-line sanitized `<runtime_info>` string for L1 v2 protocol (M8).
pub(crate) fn build_runtime_info_for_run(
    model_id: &str,
    effort: kernel::ReasoningEffort,
    conv: Option<&Conversation>,
) -> String {
    let ws = conv
        .and_then(resolve_active_workspace_dir)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "none".to_string());
    format_runtime_info(model_id, effort.as_str(), &ws)
}

/// Appends a formatted plan summary to the assistant's turn content without losing prior prose.
pub(crate) fn append_plan_markdown(total_content: &mut String, plan_md: String) {
    if total_content.trim().is_empty() {
        *total_content = plan_md;
    } else {
        total_content.push_str("\n\n");
        total_content.push_str(&plan_md);
    }
}

/// Reloads conversation capabilities, workspace binding, and workflow state to rebuild provider
/// tool lists after `request_capability` or workflow state transitions without swallowing errors.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn refresh_response_tools(
    store: &dyn Store,
    browser: &dyn BrowserDriver,
    computer: Option<&dyn ComputerDriver>,
    ssh: &SshManager,
    prepared: &PreparedRun,
    fallback_conversation: &Conversation,
    preset: Option<&Skill>,
    has_offloaded_refs: bool,
    mounted_palace_ids: &[String],
    has_memory_store: bool,
    allow_delegate: bool,
    has_plugin_host: bool,
    plugin_snapshot: &PluginToolSnapshot,
) -> Vec<Value> {
    let refreshed = compute_active_tool_flags(
        store,
        browser,
        ssh,
        &prepared.conversation_id,
        preset,
        prepared.enable_browser,
        has_offloaded_refs,
        mounted_palace_ids,
        has_memory_store,
    )
    .await;
    let fresh_conv = match store.get_conversation(&prepared.conversation_id) {
        Ok(conv) => conv,
        Err(err) => {
            tracing::warn!(
                code = "RUN-028",
                conversation_id = %prepared.conversation_id,
                error = %err,
                "Failed to reload conversation during tool refresh; retaining prior snapshot"
            );
            fallback_conversation.clone()
        }
    };
    let fresh_wf = match store.get_workflow_state(&prepared.conversation_id) {
        Ok(wf) => wf,
        Err(err) => {
            tracing::warn!(
                code = "WFL-011",
                conversation_id = %prepared.conversation_id,
                error = %err,
                "Failed to reload workflow state during tool refresh"
            );
            None
        }
    };
    build_response_tools(
        refreshed,
        allow_delegate,
        &fresh_conv,
        fresh_wf.as_ref(),
        store,
        computer,
        has_plugin_host,
        plugin_snapshot,
    ).await
}

/// Loads conversation workspace context and compiles an isolated sub-run prompt + untrusted
/// source list. Fails closed to `PermissionMode::Plan` with an explicit warning if the
/// conversation row cannot be read (never escalates to `config.default_permission_mode`).
#[allow(clippy::too_many_arguments)]
pub(crate) async fn prepare_sub_run_prompt_and_sources(
    store: &dyn Store,
    workspace_host: Option<&dyn WorkspaceHost>,
    config: &GlobalConfig,
    conversation_id: &str,
    model_id: &str,
    model_spec: &ModelSpec,
    role_preset: &Skill,
    brief_node: MessageNode,
    stored_outputs_count: usize,
    context_window: u32,
    enable_thinking: bool,
    enable_browser: bool,
    sub_effort: ReasoningEffort,
) -> (Option<Conversation>, CompiledPrompt, Arc<Vec<String>>) {
    let (bound_conv, sub_mode) = match store.get_conversation(conversation_id) {
        Ok(conv) => {
            let mode = crate::guard::delegated_permission_mode(conv.permission_mode);
            (Some(conv), mode)
        }
        Err(err) => {
            tracing::warn!(
                code = "RUN-026",
                conversation_id,
                error = %err,
                "Failed to load conversation for delegated sub-run; failing closed to PermissionMode::Plan"
            );
            (None, PermissionMode::Plan)
        }
    };
    let project_context_block = match bound_conv.as_ref() {
        Some(conv) => load_project_context_for_conversation(conv, workspace_host).await,
        None => None,
    };
    let runtime_info = build_runtime_info_for_run(model_id, sub_effort, bound_conv.as_ref());
    let brief_nodes = [brief_node];
    let compiled = compile_prompt_with_segments(&PromptCompileInput {
        config,
        preset: Some(role_preset),
        rolling_summary: None,
        active_path: &brief_nodes,
        segments: &[],
        rag_docs: &[],
        stored_outputs_count,
        context_window,
        calibration_factor: 1.0,
        window_is_estimated: model_spec.is_estimated,
        enable_thinking,
        enable_browser,
        mode: sub_mode,
        runtime_info: &runtime_info,
        project_context: project_context_block.as_deref(),
        active_plan: None,
    });
    let untrusted = Arc::new(project_context_block.into_iter().collect::<Vec<_>>());
    (bound_conv, compiled, untrusted)
}

/// Builds Responses function list combining active harness tools,
/// conversation-bound `workspace_*` tools, plan lifecycle tools (`submit_plan`/`update_plan_step`),
/// and enabled MCP plugin tools.
pub(crate) async fn build_response_tools(
    mut tool_flags: ActiveToolFlags,
    allow_delegate: bool,
    conversation: &Conversation,
    workflow: Option<&WorkflowState>,
    store: &dyn Store,
    computer: Option<&dyn ComputerDriver>,
    has_plugin_host: bool,
    plugin_snapshot: &PluginToolSnapshot,
) -> Vec<Value> {
    let computer_available = crate::tools::request_capability::computer_available(computer).await;
    tool_flags.allow_computer_requests = computer_available;
    let computer_granted = store
        .list_conversation_capabilities(&conversation.id)
        .map(|caps| caps.iter().any(|c| c.capability == CapabilityKind::Computer))
        .unwrap_or(false);
    let enable_computer = computer_available && computer_granted;
    if computer_available && !enable_computer {
        tool_flags.allow_request_capability = true;
    }

    let mut specs = active_tool_specs_for_run(tool_flags, allow_delegate, None);
    specs.push(load_skill_tool_spec());
    specs.extend(workspace_specs_for_conversation(conversation, None));
    specs.extend(plan_tool_specs(conversation.permission_mode, workflow));
    if enable_computer {
        // Plan keeps only a screenshot of one authorised window (M7).
        let plan = !mode_allows(conversation.permission_mode, ModeCapability::ComputerInput);
        specs.extend(
            computer_tool_specs()
                .into_iter()
                .filter(|spec| !plan || spec.name == COMPUTER_SCREENSHOT_TOOL_NAME),
        );
    }
    let mut tools = response_tools(&specs);
    if has_plugin_host && !plugin_snapshot.is_empty() {
        tools.extend(plugin_snapshot.response_tools());
    }
    tools
}

pub(crate) async fn preload_run_skills_if_any(
    engine: &RunEngine,
    conversation: &Conversation,
    prepared: &PreparedRun,
    sink: Arc<dyn EventSink>,
) -> AppResult<Vec<PreloadedSkill>> {
    if prepared.preload_skills.is_empty() {
        return Ok(Vec::new());
    }
    let ws_dir = resolve_active_workspace_dir(conversation);
    let ctx = LoadSkillContext {
        data_dir: engine.data_dir.as_deref(),
        workspace_root: ws_dir.as_deref(),
        conversation_id: &prepared.conversation_id,
        run_id: &prepared.run_id,
        store: engine.store.as_ref(),
        ask_gate: engine.approvals.as_ref(),
        sink,
        cancel_rx: prepared.cancel_rx.clone(),
    };
    preload_skills_for_turn(&ctx, &prepared.preload_skills).await
}

/// Propagates untrusted taint (`F4b`) whenever any preloaded `@skill` came from the untrusted
/// repository workspace (`.noexp/skills/*/SKILL.md`), so `remember` requires `AskGate`.
pub(crate) fn apply_workspace_skill_taint(
    corpus: &UntrustedCorpusRegistry,
    conversation_id: &str,
    preloaded_skills: &[PreloadedSkill],
    untrusted_sources: &mut Vec<String>,
    tainted_by_untrusted: &mut bool,
) {
    for skill in preloaded_skills {
        if skill.source == SkillSource::Workspace {
            *tainted_by_untrusted = true;
            record_untrusted_snippet(corpus, conversation_id, &skill.body);
            let trimmed = skill.body.trim();
            if !trimmed.is_empty() {
                untrusted_sources.push(trimmed.chars().take(8_000).collect());
            }
        }
    }
}

/// Builds the base system prompt for a main run including the R9 skill index (name + description ONLY).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_base_system_prompt_for_run(
    engine: &RunEngine,
    config: &GlobalConfig,
    preset: Option<&Skill>,
    conversation: &Conversation,
    enable_thinking: bool,
    enable_browser: bool,
    runtime_info: &str,
    active_plan: Option<&WorkflowState>,
    preloaded_skills: &[PreloadedSkill],
) -> BaseSystemPrompt {
    let ws_dir = resolve_active_workspace_dir(conversation);
    let summaries: Vec<SkillSummary> =
        load_unified_skills(engine.data_dir.as_deref(), ws_dir.as_deref())
            .into_iter()
            .map(|doc| doc.summary())
            .collect();
    build_base_system_prompt_with_skills(
        config,
        preset,
        enable_thinking,
        enable_browser,
        conversation.permission_mode,
        runtime_info,
        active_plan,
        &summaries,
        preloaded_skills,
    )
}

pub(crate) async fn execute_skill_agent_tool(
    tc: &ToolCallRequest,
    engine: &RunEngine,
    conversation_id: &str,
    run_id: &str,
    sink: Arc<dyn EventSink>,
    cancel_rx: watch::Receiver<bool>,
) -> AppResult<ToolExecOutcome> {
    if *cancel_rx.borrow() {
        return Ok(ToolExecOutcome::Cancelled(None));
    }
    let args: LoadSkillArgs = serde_json::from_str(&tc.arguments).map_err(|err| {
        AppError::InvalidInput(format!("Invalid load_skill arguments: {err}"))
    })?;
    let conv = engine.store.get_conversation(conversation_id)?;
    let ws_dir = resolve_active_workspace_dir(&conv);
    let ctx = LoadSkillContext {
        data_dir: engine.data_dir.as_deref(),
        workspace_root: ws_dir.as_deref(),
        conversation_id,
        run_id,
        store: engine.store.as_ref(),
        ask_gate: engine.approvals.as_ref(),
        sink,
        cancel_rx,
    };
    match execute_load_skill(&ctx, args).await {
        Ok(out) => Ok(ToolExecOutcome::Output(serde_json::to_string(&out)?)),
        Err(AppError::Cancelled(msg)) => Ok(ToolExecOutcome::Cancelled(Some(msg))),
        Err(err) => Err(err),
    }
}

pub(crate) fn execute_plan_agent_tool(
    tc: &ToolCallRequest,
    store: &dyn Store,
    conversation_id: &str,
    sink: &dyn EventSink,
) -> AppResult<ToolExecOutcome> {
    execute_plan_tool(&tc.name, &tc.arguments, store, conversation_id, sink)
}

pub(crate) fn is_workspace_tool_name(name: &str) -> bool {
    matches!(
        name,
        "workspace_read_file"
            | "workspace_glob"
            | "workspace_grep"
            | "workspace_edit_file"
            | "workspace_write_file"
            | "workspace_terminal_exec"
    )
}

/// Resolves the active local workspace directory for a conversation,
/// preferring an isolated Git worktree over the base repository root.
pub(crate) fn resolve_active_workspace_dir(conv: &Conversation) -> Option<PathBuf> {
    let raw = conv
        .worktree_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            conv.workspace_root
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })?;
    Some(PathBuf::from(raw))
}

/// Loads sandboxed `CLAUDE.md` / `AGENTS.md` + Git workspace metadata wrapped in
/// `<untrusted_project_context>` for conversations bound to a local workspace.
pub(crate) async fn load_project_context_for_conversation(
    conv: &Conversation,
    workspace_host: Option<&dyn WorkspaceHost>,
) -> Option<String> {
    let active_dir = resolve_active_workspace_dir(conv)?;
    let status = if let Some(host) = workspace_host {
        let base_root = conv
            .workspace_root
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| active_dir.to_str().unwrap_or(""));
        match host
            .inspect_workspace(base_root, conv.worktree_path.as_deref())
            .await
        {
            Ok(ws) => Some(ws),
            Err(err) => {
                tracing::warn!(
                    code = "WKS-012",
                    workspace_root = %base_root,
                    error = %err,
                    "Failed to inspect workspace git status while building project context"
                );
                None
            }
        }
    } else {
        None
    };
    build_project_context_block(status.as_ref(), &active_dir)
}

/// Enforces role-level workspace tool eligibility for delegated sub-agents via the single
/// canonical M8 workspace tool role matrix in `BuiltInRole::allowed_tools` (Rule 5).
pub(crate) fn is_workspace_tool_allowed_for_role(role: BuiltInRole, tool_name: &str) -> bool {
    is_workspace_tool_name(tool_name) && role.allows_tool(tool_name)
}

/// Returns workspace tool declarations for the active conversation.
/// An unbound conversation receives tools that resolve a workspace on first use. Plan excludes
/// file-mutating tools (`workspace_write_file`, `workspace_edit_file`) in addition to runtime `PRM-010`.
pub(crate) fn workspace_specs_for_conversation(
    conv: &Conversation,
    child_role: Option<BuiltInRole>,
) -> Vec<ToolSpec> {
    let mut specs = workspace_tool_specs();
    if !mode_allows(conv.permission_mode, ModeCapability::FileWrite) {
        specs.retain(|spec| {
            spec.name != "workspace_write_file" && spec.name != "workspace_edit_file"
        });
    }
    match child_role {
        None => specs,
        Some(role) => specs
            .into_iter()
            .filter(|spec| is_workspace_tool_allowed_for_role(role, spec.name))
            .collect(),
    }
}

/// Runs `post_turn` lifecycle hooks when the conversation is bound to a local workspace.
pub(crate) async fn maybe_run_post_turn_hooks(
    engine: &RunEngine,
    conv: &Conversation,
    config: &kernel::GlobalConfig,
    prepared: &PreparedRun,
    has_bound_workspace: bool,
    sink: &Arc<dyn EventSink>,
) {
    if !has_bound_workspace {
        return;
    }
    let Some(workspace_root) = resolve_active_workspace_dir(conv) else {
        return;
    };
    let hook_ctx = HookExecutionContext {
        workspace_root: &workspace_root,
        data_dir: engine.data_dir.as_deref(),
        conversation_id: &conv.id,
        run_id: &prepared.run_id,
        permission_mode: conv.permission_mode,
        config,
        store: engine.store.as_ref(),
        ask_gate: engine.approvals.as_ref(),
        workspace_host: engine.workspace_host.as_deref(),
        sink: Arc::clone(sink),
        cancel_rx: prepared.cancel_rx.clone(),
    };
    run_post_turn_hooks(&hook_ctx).await;
}

/// Audits the assistant's reply against `RunGroundingLedger`.
/// Returns `(grounding_warnings, optional_strict_follow_up_prompt)` enforcing at most one
/// strict verification retry per run.
pub(crate) fn evaluate_run_grounding(
    reply_text: &str,
    ledger: &Arc<Mutex<RunGroundingLedger>>,
    strict_grounding: bool,
    already_retried: bool,
) -> (Vec<String>, Option<String>) {
    let guard = ledger
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let audit = audit_completion_claims_with_mode(
        reply_text,
        &guard,
        strict_grounding && !already_retried,
    );
    (audit.grounding_warnings, audit.strict_follow_up_prompt)
}

/// Evaluates the full accumulated reply (`total_content`) against `RunGroundingLedger`.
/// If `strict_grounding` requests a single verification follow-up pass, emits
/// `AttemptReset` + `SelfHealing` phase, clears `total_content` & `partial_buf`, appends
/// the follow-up turn, records trace, and returns `None` (caller should `continue`).
/// Otherwise syncs ledger into `WorkflowState` and returns `Some(grounding_warnings)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finish_or_retry_grounding(
    store: &dyn Store,
    prepared: &PreparedRun,
    has_workspace: bool,
    turn: u32,
    ledger: &Arc<Mutex<RunGroundingLedger>>,
    strict_grounding: bool,
    already_retried: &mut bool,
    input: &mut Vec<serde_json::Value>,
    total_content: &mut String,
    total_reasoning: &str,
    partial_buf: &PartialOutputBuffer,
    trace: &RunTraceRecorder<'_>,
    sink: &dyn EventSink,
) -> Option<Vec<String>> {
    let audited_reply = total_content.clone();
    let (warnings, follow_up) =
        evaluate_run_grounding(&audited_reply, ledger, strict_grounding, *already_retried);
    if let Some(prompt) = follow_up {
        *already_retried = true;
        trace.record(
            RunPhase::SelfHealing,
            turn,
            0,
            0,
            "grounding_strict_retry",
            None,
            format!("warnings={}", warnings.len()),
        );
        emit_phase(
            sink,
            prepared,
            RunPhase::SelfHealing,
            Some("Strict grounding verification retry".to_string()),
        );
        emit_attempt_reset(sink, prepared, turn, 2);
        input
            .push(serde_json::json!({ "role": "assistant", "content": audited_reply }));
        input.push(serde_json::json!({ "role": "user", "content": prompt }));
        total_content.clear();
        partial_buf.set(total_content, total_reasoning);
        return None;
    }
    sync_ledger_to_workflow_state(
        store,
        &prepared.conversation_id,
        has_workspace,
        ledger,
        &warnings,
    );
    Some(warnings)
}

/// Persists real `read_files`, `verified_commands`, and `grounding_warnings` from this run
/// back into the conversation's `WorkflowState` when a workflow or bound workspace exists.
pub(crate) fn sync_ledger_to_workflow_state(
    store: &dyn Store,
    conversation_id: &str,
    has_workspace: bool,
    ledger: &Arc<Mutex<RunGroundingLedger>>,
    warnings: &[String],
) {
    let (read_files, verified_cmds) = {
        let guard = ledger
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (
            guard.read_files().to_vec(),
            guard.verified_command_strings(),
        )
    };
    if read_files.is_empty() && verified_cmds.is_empty() && warnings.is_empty() {
        return;
    }
    let existing = match store.get_workflow_state(conversation_id) {
        Ok(opt) => opt,
        Err(err) => {
            tracing::warn!(
                code = "WFL-010",
                conversation_id,
                error = %err,
                "Failed to load WorkflowState for grounding sync"
            );
            return;
        }
    };
    let mut wf = match existing {
        Some(state) => state,
        None if has_workspace => WorkflowState {
            conversation_id: conversation_id.to_string(),
            stage: WorkflowStage::Plan,
            ..Default::default()
        },
        None => return,
    };

    for f in read_files {
        if !wf.read_files.iter().any(|existing| existing == &f) {
            wf.read_files.push(f);
        }
    }
    for cmd in verified_cmds {
        if !wf.verified_commands.iter().any(|existing| existing == &cmd) {
            wf.verified_commands.push(cmd);
        }
    }
    wf.grounding_warnings = warnings.to_vec();

    if let Err(err) = store.save_workflow_state(&wf) {
        tracing::warn!(
            code = "WFL-011",
            conversation_id,
            error = %err,
            "Failed to persist grounding evidence into WorkflowState"
        );
    }
}

/// R3: Automatically creates a non-destructive temp-index checkpoint at the start of every root
/// turn when the conversation is bound to a Git repository (a repository without commits gets a
/// parentless snapshot). A plain folder records `turn_checkpoint_unavailable` instead.
pub(crate) async fn maybe_create_turn_checkpoint(
    engine: &RunEngine,
    conversation: &Conversation,
    active_path: &[MessageNode],
    prepared: &PreparedRun,
    has_bound_workspace: bool,
    trace: &RunTraceRecorder<'_>,
    sink: &dyn EventSink,
) {
    if !prepared.is_root_run() || !has_bound_workspace {
        return;
    }
    let Some(host) = engine.workspace_host.as_deref() else {
        return;
    };
    let Some(active_dir) = resolve_active_workspace_dir(conversation) else {
        return;
    };
    let root_path = match conversation.workspace_root.as_deref() {
        Some(r) if !r.trim().is_empty() => r,
        Some(_) | None => return,
    };
    let status = match host
        .inspect_workspace(root_path, conversation.worktree_path.as_deref())
        .await
    {
        Ok(st) => st,
        Err(err) => {
            // WS-01: the turn still runs, but without a checkpoint. Same trace event as a plain
            // folder with its own reason, and the user sees the error instead of a silent skip.
            tracing::warn!(
                module = "GIT",
                code = %err.code(),
                conversation_id = %prepared.conversation_id,
                error = %err,
                "Per-turn checkpoint unavailable: could not inspect the bound folder"
            );
            trace.record(
                RunPhase::CompilingPrompt,
                0,
                0,
                0,
                "turn_checkpoint_unavailable",
                Some(err.code()),
                format!("could not inspect the bound folder: {err}"),
            );
            let notice = AppError::coded(
                err.code(),
                err.class(),
                format!("This turn has no checkpoint and cannot be rolled back: could not inspect the bound folder ({err})"),
            );
            emit_app_error(sink, prepared, &notice, notice.class(), None, false);
            return;
        }
    };
    if !status.is_git_repo {
        // WS-01: a plain folder is valid, but the turn has no checkpoint to roll back to. Record it
        // so the gap is visible in the run trace; the workspace bar tells the user and offers Git.
        tracing::info!(
            module = "GIT",
            conversation_id = %prepared.conversation_id,
            "Per-turn checkpoint unavailable: the bound folder is not a Git repository"
        );
        trace.record(
            RunPhase::CompilingPrompt,
            0,
            0,
            0,
            "turn_checkpoint_unavailable",
            None,
            "bound folder is not a Git repository".to_string(),
        );
        return;
    }

    let user_turns = active_path
        .iter()
        .filter(|m| m.role == kernel::MessageRole::User)
        .count();
    let turn_idx = u32::try_from(user_turns).map_or(u32::MAX, |n| n.max(1));
    let label = format!("Turn {turn_idx}");
    let active_str = active_dir.to_string_lossy().into_owned();

    match host
        .create_turn_checkpoint(&prepared.conversation_id, &active_str, turn_idx, &label)
        .await
    {
        Ok(cp) => {
            if let Err(err) = engine.store.save_git_checkpoint(&cp) {
                tracing::warn!(
                    module = "GIT",
                    code = %err.code(),
                    conversation_id = %prepared.conversation_id,
                    checkpoint_id = %cp.id,
                    error = %err,
                    "Failed to persist auto turn checkpoint metadata"
                );
            } else {
                trace.record(
                    RunPhase::CompilingPrompt,
                    0,
                    0,
                    0,
                    "turn_checkpoint",
                    None,
                    format!("turn={turn_idx} id={} files={}", cp.id, cp.files_changed),
                );
            }
        }
        Err(err) => {
            tracing::warn!(
                module = "GIT",
                code = %err.code(),
                conversation_id = %prepared.conversation_id,
                turn_idx,
                error = %err,
                "Auto turn checkpoint skipped/failed"
            );
            trace.record(
                RunPhase::CompilingPrompt,
                0,
                0,
                0,
                "turn_checkpoint_failed",
                Some(err.code()),
                err.to_string(),
            );
        }
    }
}

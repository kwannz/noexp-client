//! Lightweight Lifecycle Hooks (`pre_tool`, `post_edit`, `post_turn`) (Card 3.5 Item 4 / M21 / R16, Layer 2).
//!
//! Strictly obeys Rule 2 (zero direct process spawning; executes exclusively via
//! `WorkspaceHost::exec_terminal_with_policy -> drivers::terminal::spawn_sandboxed`) and
//! Rule 3 (`CORE_LAYER_ORDER = 2`).

use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use tokio::sync::watch;
use uuid::Uuid;

use crate::context::stored_output::clip_chars;
use crate::guard::grounding::normalize_rel_string;
use crate::guard::mode_policy::{mode_allows, require_mode_capability, ModeCapability};
use crate::guard::rules::evaluate_user_rules;
use crate::guard::user_rules::load_guard_policy_for_target;
use crate::guard::{
    check_fixed_command_baseline, evaluate_workspace_action, matches_any_command_prefix, AskGate,
    AskOutcome, PermissionVerdict, WorkspaceAction,
};
use crate::prompt::templates::wrap_untrusted_block;
use crate::run::hooks_config::{
    canonical_workspace_key, hook_matches_post_edit_glob, hook_matches_pre_tool, load_global_hooks,
    load_workspace_hooks, HookEventKind, ParsedHook, WorkspaceHookFile, WORKSPACE_HOOKS_REL_PATH,
};
use kernel::{
    AppError, AppResult, AskKind, AskRequest, ErrorClass, EventSink, GlobalConfig, PermissionMode,
    RiskCategory, RuleLayer, RunErrorPayload, RunEvent, RunTraceEvent, SandboxAvailability, Store,
    TerminalExecRequest, TerminalExecResult, TerminalSandboxPolicy, WorkspaceHost,
};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceHookSummary {
    pub source: String,
    pub event: String,
    pub command: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub glob: Option<String>,
    pub timeout_secs: u32,
    pub trusted: bool,
    pub approved: bool,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub config_sha256: Option<String>,
}

pub use crate::run::hooks_config::{DEFAULT_HOOK_TIMEOUT_SECS, MAX_HOOK_TIMEOUT_SECS};
pub const HOOK_ACTIVE_ENV: &str = "NOEXP_HOOK_ACTIVE";
pub const MAX_HOOKS_PER_EVENT: usize = 3;
const MAX_HOOK_OUTPUT_CHARS: usize = 2_400;
const HOOK_OUTPUT_TRUNCATED_MARKER: &str = "\n...[hook output truncated]";

#[derive(Clone)]
pub struct HookExecutionContext<'a> {
    pub workspace_root: &'a Path,
    pub data_dir: Option<&'a Path>,
    pub conversation_id: &'a str,
    pub run_id: &'a str,
    pub permission_mode: PermissionMode,
    pub config: &'a GlobalConfig,
    pub store: &'a dyn Store,
    pub ask_gate: &'a AskGate,
    pub workspace_host: Option<&'a dyn WorkspaceHost>,
    pub sink: Arc<dyn EventSink>,
    pub cancel_rx: watch::Receiver<bool>,
}

/// Lists all global (`<data_dir>/hooks.json`) and repository (`<workspace_root>/.noexp/hooks.json`)
/// lifecycle hooks with their trust & SHA-256 approval status for UI/API inspection.
pub fn list_workspace_hooks_for_dir(
    store: &dyn Store,
    workspace_root: &Path,
    data_dir: Option<&Path>,
) -> AppResult<Vec<WorkspaceHookSummary>> {
    let mut out = Vec::new();
    if let Some(dir) = data_dir {
        for hook in load_global_hooks(dir)? {
            out.push(WorkspaceHookSummary {
                source: hook.source.to_string(),
                event: hook.event.as_str().to_string(),
                command: hook.command,
                glob: hook.glob,
                timeout_secs: hook.timeout_secs,
                trusted: true,
                approved: true,
                config_sha256: None,
            });
        }
    }
    if let Some(ws_file) = load_workspace_hooks(store, workspace_root)? {
        for hook in ws_file.hooks {
            out.push(WorkspaceHookSummary {
                source: hook.source.to_string(),
                event: hook.event.as_str().to_string(),
                command: hook.command,
                glob: hook.glob,
                timeout_secs: hook.timeout_secs,
                trusted: false,
                approved: ws_file.approved,
                config_sha256: Some(ws_file.sha256.clone()),
            });
        }
    }
    Ok(out)
}

/// Explicitly approves `<workspace_root>/.noexp/hooks.json` after verifying that its live
/// SHA-256 matches `expected_sha256` (preventing TOCTOU approval of modified hook commands).
pub fn approve_workspace_hooks_for_dir(
    store: &dyn Store,
    workspace_root: &Path,
    data_dir: Option<&Path>,
    expected_sha256: &str,
) -> AppResult<Vec<WorkspaceHookSummary>> {
    let expected = expected_sha256.trim().to_ascii_lowercase();
    if expected.is_empty() {
        return Err(AppError::InvalidInput(
            "config_sha256 cannot be empty when approving workspace hooks".to_string(),
        ));
    }
    let Some(ws_file) = load_workspace_hooks(store, workspace_root)? else {
        return Err(AppError::NotFound(format!(
            "No {WORKSPACE_HOOKS_REL_PATH} found in workspace '{}'",
            workspace_root.display()
        )));
    };
    if ws_file.sha256 != expected {
        return Err(AppError::coded(
            "HOK-002",
            ErrorClass::UserFixable,
            format!(
                "Workspace hooks file changed before approval (expected sha256:{expected}, current sha256:{}). Review the updated commands before approving.",
                ws_file.sha256
            ),
        ));
    }
    let key = canonical_workspace_key(workspace_root);
    store.save_hook_approval(&key, &ws_file.sha256)?;
    list_workspace_hooks_for_dir(store, workspace_root, data_dir)
}

/// Runs matching `pre_tool` hooks before write/edit/terminal workspace tools.
/// A non-zero exit code blocks the tool call with `HOK-010`.
pub async fn run_pre_tool_hooks(ctx: &HookExecutionContext<'_>, tool_name: &str) -> AppResult<()> {
    if recursion_guard_active()? {
        record_hook_trace(
            ctx,
            "pre_tool",
            None,
            format!("skipped: {HOOK_ACTIVE_ENV}=1 recursion guard (tool={tool_name})"),
        );
        return Ok(());
    }
    if *ctx.cancel_rx.borrow() {
        return Err(AppError::Cancelled(format!(
            "pre_tool hook cancelled before start (tool={tool_name})"
        )));
    }

    let hooks = collect_runnable_hooks(ctx, HookEventKind::PreTool, |h| {
        hook_matches_pre_tool(h, tool_name)
    })
    .await?;

    for hook in hooks.into_iter().take(MAX_HOOKS_PER_EVENT) {
        match run_guarded_hook(ctx, &hook).await? {
            HookRunOutcome::Executed(res) => {
                if res.exit_code != 0 {
                    let detail = combine_hook_output(&res);
                    return Err(AppError::coded(
                        "HOK-010",
                        ErrorClass::UserFixable,
                        format!(
                            "pre_tool hook blocked '{tool_name}' (exit={}): {detail}",
                            res.exit_code
                        ),
                    ));
                }
            }
            HookRunOutcome::Blocked { code, reason } => {
                return Err(AppError::coded(
                    code,
                    ErrorClass::UserFixable,
                    format!("pre_tool hook blocked by security policy ({code}): {reason}"),
                ));
            }
        }
    }
    Ok(())
}

/// Runs matching `pre_commit` hooks before R10 `git commit` (M21 / R16).
/// Refused unless `mode_allows(mode, GitCommit)` (Plan withholds it, PRM-012), enforced by R1 OS sandbox + M3 fixed baseline & user rules,
/// `NOEXP_HOOK_ACTIVE=1` recursion guard, timeout <= 60s, max 3 hooks, and < 1s cancellation.
/// Any non-zero exit code or security policy block aborts the commit with an explicit reason.
pub async fn run_pre_commit_hooks(
    ctx: &HookExecutionContext<'_>,
    files: &[String],
) -> AppResult<()> {
    require_mode_capability(ctx.permission_mode, ModeCapability::GitCommit)?;
    if recursion_guard_active()? {
        record_hook_trace(
            ctx,
            "pre_commit",
            None,
            format!(
                "skipped: {HOOK_ACTIVE_ENV}=1 recursion guard (files={})",
                files.len()
            ),
        );
        return Ok(());
    }
    if *ctx.cancel_rx.borrow() {
        return Err(AppError::Cancelled(
            "pre_commit hook cancelled before start".to_string(),
        ));
    }

    let hooks = collect_runnable_hooks(ctx, HookEventKind::PreCommit, |_| true).await?;
    if hooks.len() > MAX_HOOKS_PER_EVENT {
        record_hook_trace(
            ctx,
            "pre_commit",
            None,
            format!(
                "capped {} matching pre_commit hooks to limit {MAX_HOOKS_PER_EVENT}",
                hooks.len()
            ),
        );
    }

    for hook in hooks.into_iter().take(MAX_HOOKS_PER_EVENT) {
        match run_guarded_hook(ctx, &hook).await? {
            HookRunOutcome::Executed(res) => {
                if res.exit_code != 0 {
                    let detail = combine_hook_output(&res);
                    let reason = if detail.is_empty() {
                        format!(
                            "pre_commit hook '{}' exited with status {}",
                            redact_hook_command(&hook.command),
                            res.exit_code
                        )
                    } else {
                        format!(
                            "pre_commit hook blocked commit (exit={}): {detail}",
                            res.exit_code
                        )
                    };
                    return Err(AppError::coded("HOK-010", ErrorClass::UserFixable, reason));
                }
            }
            HookRunOutcome::Blocked { code, reason } => {
                return Err(AppError::coded(
                    code,
                    ErrorClass::UserFixable,
                    format!("pre_commit hook blocked by security policy ({code}): {reason}"),
                ));
            }
        }
    }
    Ok(())
}

/// Runs matching `post_edit` hooks after `workspace_edit_file` / `workspace_write_file`.
/// Skipped unless `mode_allows(mode, FileWrite)` (Plan withholds it). Returns bounded output wrapped in
/// `<untrusted_tool_output kind="hook">` when any hook produced diagnostics or a policy/config notice.
pub async fn run_post_edit_hooks(
    ctx: &HookExecutionContext<'_>,
    edited_rel_path: &str,
) -> Option<String> {
    if !mode_allows(ctx.permission_mode, ModeCapability::FileWrite) {
        return None;
    }
    match recursion_guard_active() {
        Ok(false) => {}
        Ok(true) => {
            record_hook_trace(
                ctx,
                "post_edit",
                None,
                format!("skipped: {HOOK_ACTIVE_ENV}=1 recursion guard (path={edited_rel_path})"),
            );
            return None;
        }
        Err(err) => {
            let notice = format!("[post_edit] hooks not run [{}]: {err}", err.code());
            return Some(wrap_untrusted_block(
                "untrusted_tool_output",
                "kind=\"hook\"",
                &notice,
            ));
        }
    }
    if *ctx.cancel_rx.borrow() {
        return None;
    }

    let norm_path = normalize_rel_string(edited_rel_path);
    let hooks = match collect_runnable_hooks(ctx, HookEventKind::PostEdit, |h| {
        hook_matches_post_edit_glob(h, &norm_path)
    })
    .await
    {
        Ok(list) => list,
        Err(AppError::Cancelled(reason)) => {
            record_hook_trace(
                ctx,
                "post_edit",
                Some("RUN-010"),
                format!("cancelled during hook approval: {reason}"),
            );
            return None;
        }
        Err(err) => {
            let notice = format!(
                "[post_edit] hooks configuration error [{}]: {err}",
                err.code()
            );
            let clipped = clip_chars(&notice, MAX_HOOK_OUTPUT_CHARS, HOOK_OUTPUT_TRUNCATED_MARKER);
            return Some(wrap_untrusted_block(
                "untrusted_tool_output",
                "kind=\"hook\"",
                &clipped,
            ));
        }
    };

    if hooks.is_empty() {
        return None;
    }

    let total_matched = hooks.len();
    if total_matched > MAX_HOOKS_PER_EVENT {
        record_hook_trace(
            ctx,
            "post_edit",
            None,
            format!(
                "capped {total_matched} matching post_edit hooks to limit {MAX_HOOKS_PER_EVENT}"
            ),
        );
    }

    let mut sections: Vec<String> = Vec::new();
    for hook in hooks.into_iter().take(MAX_HOOKS_PER_EVENT) {
        match run_guarded_hook(ctx, &hook).await {
            Ok(HookRunOutcome::Executed(res)) => {
                let body = combine_hook_output(&res);
                sections.push(format!(
                    "[post_edit:{}] exit={} ({}ms)\n{}",
                    redact_hook_command(&hook.command),
                    res.exit_code,
                    res.duration_ms,
                    if body.is_empty() {
                        "(no output)"
                    } else {
                        &body
                    }
                ));
            }
            Ok(HookRunOutcome::Blocked { code, reason }) => {
                sections.push(format!(
                    "[post_edit:{}] blocked [{code}]: {reason}",
                    redact_hook_command(&hook.command)
                ));
            }
            Err(AppError::Cancelled(_)) => {
                sections.push(format!(
                    "[post_edit:{}] cancelled",
                    redact_hook_command(&hook.command)
                ));
                break;
            }
            Err(err) => {
                sections.push(format!(
                    "[post_edit:{}] failed [{}]: {err}",
                    redact_hook_command(&hook.command),
                    err.code()
                ));
            }
        }
    }

    if sections.is_empty() {
        return None;
    }

    let joined = clip_chars(
        &sections.join("\n\n"),
        MAX_HOOK_OUTPUT_CHARS,
        HOOK_OUTPUT_TRUNCATED_MARKER,
    );
    Some(wrap_untrusted_block(
        "untrusted_tool_output",
        "kind=\"hook\"",
        &joined,
    ))
}

/// Runs matching `post_turn` hooks at the end of a normal assistant turn.
/// Logs results and records `run_trace` (`event = "lifecycle_hook"`) without mutating assistant output.
pub async fn run_post_turn_hooks(ctx: &HookExecutionContext<'_>) {
    match recursion_guard_active() {
        Ok(false) => {}
        Ok(true) => {
            record_hook_trace(
                ctx,
                "post_turn",
                None,
                format!("skipped: {HOOK_ACTIVE_ENV}=1 recursion guard"),
            );
            return;
        }
        Err(err) => {
            emit_hook_non_terminal_error(
                ctx,
                err.code(),
                format!("post_turn hooks not run: {err}"),
            );
            return;
        }
    }
    if *ctx.cancel_rx.borrow() {
        return;
    }

    let hooks = match collect_runnable_hooks(ctx, HookEventKind::PostTurn, |_| true).await {
        Ok(list) => list,
        Err(AppError::Cancelled(reason)) => {
            record_hook_trace(
                ctx,
                "post_turn",
                Some("RUN-010"),
                format!("cancelled during hook approval: {reason}"),
            );
            return;
        }
        Err(err) => {
            tracing::warn!(
                module = "HOK",
                code = %err.code(),
                error = %err,
                "post_turn hook configuration failed"
            );
            return;
        }
    };

    for hook in hooks.into_iter().take(MAX_HOOKS_PER_EVENT) {
        match run_guarded_hook(ctx, &hook).await {
            Ok(HookRunOutcome::Executed(res)) => {
                tracing::info!(
                    module = "HOK",
                    event = "post_turn",
                    exit_code = res.exit_code,
                    duration_ms = res.duration_ms,
                    cmd = %redact_hook_command(&hook.command),
                    "Completed post_turn lifecycle hook"
                );
            }
            Ok(HookRunOutcome::Blocked { code, reason }) => {
                tracing::warn!(
                    module = "HOK",
                    code,
                    reason = %reason,
                    "post_turn lifecycle hook blocked by policy"
                );
            }
            Err(AppError::Cancelled(_)) => break,
            Err(err) => {
                tracing::warn!(
                    module = "HOK",
                    code = %err.code(),
                    error = %err,
                    "post_turn lifecycle hook execution failed"
                );
            }
        }
    }
}

enum HookRunOutcome {
    Executed(TerminalExecResult),
    Blocked { code: &'static str, reason: String },
}

fn recursion_guard_active() -> AppResult<bool> {
    Ok(kernel::env_flag(HOOK_ACTIVE_ENV)?.unwrap_or(false))
}

fn emit_hook_non_terminal_error(ctx: &HookExecutionContext<'_>, code: &str, message: String) {
    ctx.sink.emit(RunEvent::Error(RunErrorPayload {
        run_id: ctx.run_id.to_string(),
        conversation_id: ctx.conversation_id.to_string(),
        message_id: String::new(),
        message,
        retry_attempt: None,
        terminal: false,
        error_code: Some(code.to_string()),
        source_file: None,
        source_line: None,
        module_path: Some("core::run::hooks".to_string()),
        seq: None,
        error_class: None,
    }));
}

async fn collect_runnable_hooks<F>(
    ctx: &HookExecutionContext<'_>,
    event: HookEventKind,
    predicate: F,
) -> AppResult<Vec<ParsedHook>>
where
    F: Fn(&ParsedHook) -> bool,
{
    let mut runnable = Vec::new();
    if let Some(dir) = ctx.data_dir {
        match load_global_hooks(dir) {
            Ok(global_hooks) => {
                for hook in global_hooks {
                    if hook.event == event && predicate(&hook) {
                        runnable.push(hook);
                    }
                }
            }
            Err(err) => {
                let msg = format!("Failed to load global hooks.json: {err}");
                tracing::warn!(
                    module = "HOK",
                    code = %err.code(),
                    event = event.as_str(),
                    error = %err,
                    "Global lifecycle hooks configuration failed to load"
                );
                record_hook_trace(ctx, event.as_str(), Some(err.code()), msg.clone());
                emit_hook_non_terminal_error(ctx, err.code(), msg);
                return Err(err);
            }
        }
    }

    let ws_opt = match load_workspace_hooks(ctx.store, ctx.workspace_root) {
        Ok(opt) => opt,
        Err(err) => {
            let msg = format!("Failed to load workspace {WORKSPACE_HOOKS_REL_PATH}: {err}");
            tracing::warn!(
                module = "HOK",
                code = %err.code(),
                event = event.as_str(),
                error = %err,
                "Workspace lifecycle hooks configuration failed to load"
            );
            record_hook_trace(ctx, event.as_str(), Some(err.code()), msg.clone());
            emit_hook_non_terminal_error(ctx, err.code(), msg);
            return Err(err);
        }
    };

    if let Some(ws_file) = ws_opt {
        let matching_ws: Vec<ParsedHook> = ws_file
            .hooks
            .iter()
            .filter(|h| h.event == event && predicate(h))
            .cloned()
            .collect();
        if !matching_ws.is_empty() {
            let approved = if ws_file.approved {
                true
            } else {
                request_workspace_hooks_approval(ctx, &ws_file, event).await?
            };
            if approved {
                runnable.extend(matching_ws);
            }
        }
    }
    Ok(runnable)
}

async fn request_workspace_hooks_approval(
    ctx: &HookExecutionContext<'_>,
    ws_file: &WorkspaceHookFile,
    trigger_event: HookEventKind,
) -> AppResult<bool> {
    let sha = &ws_file.sha256;
    let short_sha: String = sha.chars().take(12).collect();
    let mut actions_preview = Vec::with_capacity(ws_file.hooks.len() + 1);
    actions_preview.push(format!("sha256:{sha}"));
    for hook in &ws_file.hooks {
        actions_preview.push(format!(
            "[{}] {} (timeout={}s)",
            hook.event.as_str(),
            hook.command,
            hook.timeout_secs
        ));
    }

    let req = AskRequest {
        request_id: Uuid::new_v4().to_string(),
        conversation_id: ctx.conversation_id.to_string(),
        space_id: None,
        kind: AskKind::GuardAction,
        category: RiskCategory::HighRiskSsh,
        summary: format!("Approve repository lifecycle hooks ({WORKSPACE_HOOKS_REL_PATH})"),
        why_asked: format!(
            "Repository file '{WORKSPACE_HOOKS_REL_PATH}' (sha256:{sha}) is an untrusted hook configuration triggered on '{}'. Review all commands before approving; any change to the file invalidates this approval.",
            trigger_event.as_str()
        ),
        rule_id: Some(format!("hook.workspace_approval.{short_sha}")),
        rule_layer: Some(RuleLayer::Fixed),
        matched_snippet: Some(format!("sha256:{sha}")),
        merged_items: Vec::new(),
        target_url: None,
        actions_preview,
        created_at: Utc::now().to_rfc3339(),
    };

    let mut cancel_rx = ctx.cancel_rx.clone();
    match ctx
        .ask_gate
        .ask_and_wait(
            Some(ctx.run_id),
            req,
            Some(&mut cancel_rx),
            ctx.sink.as_ref(),
        )
        .await
    {
        AskOutcome::Approved { .. } => {
            let key = canonical_workspace_key(ctx.workspace_root);
            ctx.store.save_hook_approval(&key, sha)?;
            record_hook_trace(
                ctx,
                trigger_event.as_str(),
                None,
                format!("approved workspace hooks sha256:{short_sha}"),
            );
            Ok(true)
        }
        AskOutcome::Denied { error, .. } => {
            let msg = format!(
                "Workspace hooks ({WORKSPACE_HOOKS_REL_PATH}, sha256:{short_sha}) were not approved and will not execute: {error}"
            );
            record_hook_trace(ctx, trigger_event.as_str(), Some("HOK-001"), msg.clone());
            emit_hook_non_terminal_error(ctx, "HOK-001", msg);
            Ok(false)
        }
        AskOutcome::Cancelled => Err(AppError::Cancelled(
            "Workspace hook approval cancelled".to_string(),
        )),
    }
}

async fn run_guarded_hook(
    ctx: &HookExecutionContext<'_>,
    hook: &ParsedHook,
) -> AppResult<HookRunOutcome> {
    if *ctx.cancel_rx.borrow() {
        return Err(AppError::Cancelled(
            "Lifecycle hook cancelled before start".to_string(),
        ));
    }

    let cmd = hook.command.as_str();
    let redacted = redact_hook_command(cmd);

    // 1. M3 Fixed safety baseline + configured deny prefixes + mode/command guard
    if let Some(violation) = check_fixed_command_baseline(cmd) {
        record_hook_trace(
            ctx,
            hook.event.as_str(),
            Some("GRD-033"),
            format!(
                "source={} blocked_fixed cmd={} reason={}",
                hook.source, redacted, violation.reason
            ),
        );
        return Ok(HookRunOutcome::Blocked {
            code: "GRD-033",
            reason: violation.reason,
        });
    }
    if matches_any_command_prefix(cmd, &ctx.config.command_deny_prefixes, false) {
        let reason = format!("Hook command blocked by configured deny prefix: {redacted}");
        record_hook_trace(
            ctx,
            hook.event.as_str(),
            Some("GRD-032"),
            format!("source={} blocked_prefix cmd={}", hook.source, redacted),
        );
        return Ok(HookRunOutcome::Blocked {
            code: "GRD-032",
            reason,
        });
    }
    if let PermissionVerdict::Deny { code, reason, .. } = evaluate_workspace_action(
        ctx.workspace_root,
        ctx.permission_mode,
        ctx.config,
        &[],
        WorkspaceAction::ExecCommand { command: cmd },
    ) {
        record_hook_trace(
            ctx,
            hook.event.as_str(),
            Some(code),
            format!(
                "source={} blocked_action cmd={} reason={}",
                hook.source, redacted, reason
            ),
        );
        return Ok(HookRunOutcome::Blocked { code, reason });
    }

    // 2. M3 User guard rules (target="terminal" includes target="all" and fails closed)
    let policy = load_guard_policy_for_target(ctx.store, "terminal");
    let finding = evaluate_user_rules(
        &policy,
        cmd,
        None,
        None,
        &[format!(
            "Run lifecycle hook ({}): {redacted}",
            hook.event.as_str()
        )],
        RiskCategory::HighRiskSsh,
    )
    .into_iter()
    .max_by_key(|f| f.denied_by_policy);
    if let Some(f) = finding {
        if f.denied_by_policy {
            record_hook_trace(
                ctx,
                hook.event.as_str(),
                Some("GRD-012"),
                format!(
                    "source={} blocked_user_rule cmd={} reason={}",
                    hook.source, redacted, f.summary
                ),
            );
            return Ok(HookRunOutcome::Blocked {
                code: "GRD-012",
                reason: f.summary,
            });
        }
        let ask_req = AskRequest {
            request_id: Uuid::new_v4().to_string(),
            conversation_id: ctx.conversation_id.to_string(),
            space_id: None,
            kind: AskKind::GuardAction,
            category: f.category,
            summary: format!(
                "Confirm lifecycle hook ({}): {redacted}",
                hook.event.as_str()
            ),
            why_asked: f.summary.clone(),
            rule_id: Some(f.matched_rule),
            rule_layer: Some(f.rule_layer),
            matched_snippet: Some(redacted.clone()),
            merged_items: Vec::new(),
            target_url: None,
            actions_preview: vec![format!("[{}] {cmd}", hook.event.as_str())],
            created_at: Utc::now().to_rfc3339(),
        };
        let mut cancel_rx = ctx.cancel_rx.clone();
        match ctx
            .ask_gate
            .ask_and_wait(
                Some(ctx.run_id),
                ask_req,
                Some(&mut cancel_rx),
                ctx.sink.as_ref(),
            )
            .await
        {
            AskOutcome::Approved { .. } => {}
            AskOutcome::Denied { error, .. } => {
                record_hook_trace(
                    ctx,
                    hook.event.as_str(),
                    Some("GRD-012"),
                    format!("source={} user_ask_denied cmd={}", hook.source, redacted),
                );
                return Ok(HookRunOutcome::Blocked {
                    code: "GRD-012",
                    reason: error.to_string(),
                });
            }
            AskOutcome::Cancelled => {
                return Err(AppError::Cancelled(
                    "Lifecycle hook confirmation cancelled".to_string(),
                ));
            }
        }
    }

    // 3. R1 OS sandbox enforcement via WorkspaceHost::exec_terminal_with_policy -> spawn_sandboxed
    let Some(host) = ctx.workspace_host else {
        let reason = "WorkspaceHost is unavailable; refusing to bypass configured lifecycle hook"
            .to_string();
        tracing::warn!(
            module = "HOK",
            code = "WKS-010",
            event = hook.event.as_str(),
            source = hook.source,
            "{reason}"
        );
        record_hook_trace(
            ctx,
            hook.event.as_str(),
            Some("WKS-010"),
            format!("source={} blocked_no_host cmd={}", hook.source, redacted),
        );
        return Ok(HookRunOutcome::Blocked {
            code: "WKS-010",
            reason,
        });
    };
    if let SandboxAvailability::Unavailable { reason } = host.sandbox_availability() {
        record_hook_trace(
            ctx,
            hook.event.as_str(),
            Some("TRM-020"),
            format!("source={} blocked_unsandboxed reason={reason}", hook.source),
        );
        return Ok(HookRunOutcome::Blocked {
            code: "TRM-020",
            reason: format!("OS sandbox unavailable for lifecycle hook: {reason}"),
        });
    }

    let mut sandbox_policy = TerminalSandboxPolicy::for_workspace(
        Some(ctx.workspace_root.to_path_buf()),
        ctx.data_dir.map(Path::to_path_buf),
        !mode_allows(ctx.permission_mode, ModeCapability::FileWrite),
    );
    sandbox_policy.hook_active = true;

    let exec_id = format!("hook-{}", Uuid::new_v4().simple());
    let req = TerminalExecRequest {
        exec_id: Some(exec_id.clone()),
        conversation_id: Some(ctx.conversation_id.to_string()),
        cwd: Some(ctx.workspace_root.to_string_lossy().to_string()),
        command: cmd.to_string(),
        timeout_secs: Some(hook.timeout_secs.clamp(1, MAX_HOOK_TIMEOUT_SECS)),
    };

    let mut cancel_rx = ctx.cancel_rx.clone();
    let exec_fut = host.exec_terminal_with_policy(&req, &sandbox_policy, None);
    let result = tokio::select! {
        biased;
        _ = async {
            while !*cancel_rx.borrow() {
                if cancel_rx.changed().await.is_err() {
                    std::future::pending::<()>().await;
                }
            }
        } => {
            if let Err(err) = host.cancel_terminal(&exec_id).await {
                tracing::warn!(
                    module = "HOK",
                    code = "HOK-011",
                    exec_id = %exec_id,
                    error = %err,
                    "Failed to cancel running lifecycle hook process"
                );
            }
            record_hook_trace(
                ctx,
                hook.event.as_str(),
                Some("RUN-010"),
                format!("source={} cancelled cmd={}", hook.source, redacted),
            );
            return Err(AppError::Cancelled(format!(
                "Lifecycle hook cancelled (exec_id={exec_id})"
            )));
        }
        outcome = exec_fut => match outcome {
            Ok(res) => res,
            Err(err) => {
                record_hook_trace(
                    ctx,
                    hook.event.as_str(),
                    Some(err.code()),
                    format!("source={} error={} cmd={}", hook.source, err.code(), redacted),
                );
                return Err(err);
            }
        }
    };

    record_hook_trace(
        ctx,
        hook.event.as_str(),
        if result.exit_code == 0 {
            None
        } else {
            Some("HOK-010")
        },
        format!(
            "hook_event={} source={} exit={} ms={} cmd={}",
            hook.event.as_str(),
            hook.source,
            result.exit_code,
            result.duration_ms,
            redacted
        ),
    );
    Ok(HookRunOutcome::Executed(result))
}

fn combine_hook_output(res: &TerminalExecResult) -> String {
    let stdout = res.stdout.trim();
    let stderr = res.stderr.trim();
    match (stdout.is_empty(), stderr.is_empty()) {
        (true, true) => String::new(),
        (false, true) => clip_chars(stdout, MAX_HOOK_OUTPUT_CHARS, HOOK_OUTPUT_TRUNCATED_MARKER),
        (true, false) => clip_chars(stderr, MAX_HOOK_OUTPUT_CHARS, HOOK_OUTPUT_TRUNCATED_MARKER),
        (false, false) => clip_chars(
            &format!("{stdout}\n{stderr}"),
            MAX_HOOK_OUTPUT_CHARS,
            HOOK_OUTPUT_TRUNCATED_MARKER,
        ),
    }
}

fn redact_hook_command(cmd: &str) -> String {
    let mut parts = Vec::new();
    for tok in cmd.split_whitespace() {
        let lower = tok.to_ascii_lowercase();
        if let Some((k, _)) = tok.split_once('=') {
            let kl = k.to_ascii_lowercase();
            if kl.contains("key")
                || kl.contains("token")
                || kl.contains("secret")
                || kl.contains("pass")
            {
                parts.push(format!("{k}=[REDACTED]"));
                continue;
            }
        }
        if lower.starts_with("sk-") || lower.starts_with("ghp_") || lower.starts_with("bearer_") {
            parts.push("[REDACTED]".to_string());
        } else {
            parts.push(tok.to_string());
        }
    }
    clip_chars(&parts.join(" "), 160, HOOK_OUTPUT_TRUNCATED_MARKER)
}

fn record_hook_trace(
    ctx: &HookExecutionContext<'_>,
    hook_event: &str,
    error_code: Option<&str>,
    summary: String,
) {
    if let Err(err) = ctx.store.append_run_trace(&RunTraceEvent {
        run_id: ctx.run_id.to_string(),
        parent_run_id: None,
        conversation_id: ctx.conversation_id.to_string(),
        seq: 0,
        ts: Utc::now().to_rfc3339(),
        phase: "executing_tool".to_string(),
        turn: 0,
        attempt: 0,
        step: 0,
        role: Some("assistant".to_string()),
        event: "lifecycle_hook".to_string(),
        error_code: error_code.map(ToString::to_string),
        summary: format!("event={hook_event} {summary}"),
    }) {
        tracing::warn!(
            code = "TRC-002",
            error = %err,
            hook_event,
            "Failed to record lifecycle_hook run_trace"
        );
    }
}

//! Sandboxed project workspace tools (`workspace_read_file`, `workspace_write_file`,
//! `workspace_terminal_exec`) (v0.4.0, Layer 1).
//!
//! Strictly obeys Rule 3 (`CORE_LAYER_ORDER = 1`): imports only `crate::guard`, `kernel`,
//! and `std`/`serde_json`/`chrono`/`uuid`/`tokio`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::watch;
use uuid::Uuid;

use crate::guard::{
    evaluate_workspace_action_with_grants, resolve_sandboxed_path, AskGate, AskOutcome,
    PermissionVerdict, WorkspaceAction, RULE_COLLABORATE_WRITE,
};
use crate::guard::rules::evaluate_user_rules;
use crate::guard::user_rules::load_guard_policy_for_target;
use kernel::{
    AppError, AppResult, AskRequest, AskKind, BackgroundTaskInfo, BackgroundTaskKind,
    BackgroundTaskStatus, ErrorClass, EventSink, GlobalConfig, RunEvent, StoredOutput,
    PermissionMode, RiskCategory, RuleLayer, RunTraceEvent, SandboxAvailability, Store,
    TerminalExecRequest, TerminalExecResult, TerminalSandboxPolicy, TerminalStreamChunkPayload,
    WorkspaceHost, DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};

type TerminalChunkCallback = Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>;

pub const WORKSPACE_READ_TOOL_NAME: &str = "workspace_read_file";
pub const WORKSPACE_WRITE_TOOL_NAME: &str = "workspace_write_file";
pub const WORKSPACE_TERMINAL_TOOL_NAME: &str = "workspace_terminal_exec";
/// Hard file-size ceiling checked via `std::fs::metadata` before reading a workspace file into RAM.
pub const MAX_WORKSPACE_READ_BYTES: u64 = 5 * 1024 * 1024;

/// Execution context for sandboxed workspace tools.
pub struct WorkspaceToolContext<'a> {
    pub workspace_root: &'a Path,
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

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceReadArgs {
    pub path: String,
    #[serde(default)]
    pub start_line: Option<usize>,
    #[serde(default)]
    pub max_lines: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceReadOutput {
    pub path: String,
    pub content: String,
    pub total_lines: usize,
    pub truncated: bool,
    pub stored_output_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceWriteArgs {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceWriteOutput {
    pub path: String,
    pub bytes_written: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_diagnostics: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceTerminalArgs {
    pub command: String,
    #[serde(default)]
    pub timeout_secs: Option<u32>,
    #[serde(default)]
    pub background: bool,
    #[serde(default)]
    pub watch_regex: Option<String>,
}

pub fn workspace_read_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "path": {
                "type": "string",
                "description": "Relative or workspace-scoped path to read inside the bound project directory."
            },
            "start_line": {
                "type": "integer",
                "minimum": 1,
                "description": "Optional 1-based starting line number."
            },
            "max_lines": {
                "type": "integer",
                "minimum": 1,
                "maximum": 500,
                "description": "Optional maximum number of lines to return."
            }
        },
        "required": ["path"],
        "additionalProperties": false
    })
}

pub fn workspace_write_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "path": {
                "type": "string",
                "description": "Relative or workspace-scoped file path to write inside the bound project directory."
            },
            "content": {
                "type": "string",
                "description": "Complete UTF-8 file content to write."
            }
        },
        "required": ["path", "content"],
        "additionalProperties": false
    })
}

pub fn workspace_terminal_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "command": {
                "type": "string",
                "description": "Shell command to run inside the bound project workspace or Git worktree."
            },
            "timeout_secs": {
                "type": "integer",
                "minimum": 1,
                "maximum": 600,
                "description": "Optional timeout in seconds (default 60)."
            },
            "background": {
                "type": "boolean",
                "description": "When true, run in background and return a job ID immediately; wakes the agent on watch_regex match or process exit."
            },
            "watch_regex": {
                "type": "string",
                "description": "Optional regex watched line-by-line when background=true; triggers an agent wake-up (rate-limited to once per 10s)."
            }
        },
        "required": ["command"],
        "additionalProperties": false
    })
}

pub fn execute_workspace_read_file(
    ctx: &WorkspaceToolContext<'_>,
    args: WorkspaceReadArgs,
) -> AppResult<WorkspaceReadOutput> {
    let raw = PathBuf::from(args.path.trim());
    if args.path.trim().is_empty() {
        return Err(AppError::InvalidInput("File path cannot be empty".to_string()));
    }
    let resolved = resolve_sandboxed_path(ctx.workspace_root, &raw, false)?;
    let meta = std::fs::metadata(&resolved).map_err(|err| {
        AppError::InvalidInput(format!("Failed to inspect '{}': {err}", args.path.trim()))
    })?;
    if !meta.is_file() {
        return Err(AppError::InvalidInput(format!(
            "Target '{}' is not a regular file",
            args.path.trim()
        )));
    }
    if meta.len() > MAX_WORKSPACE_READ_BYTES {
        return Err(AppError::coded(
            "WKS-011",
            ErrorClass::UserFixable,
            format!(
                "File '{}' ({} bytes) exceeds maximum readable size of {} bytes",
                args.path.trim(),
                meta.len(),
                MAX_WORKSPACE_READ_BYTES
            ),
        ));
    }
    let text = std::fs::read_to_string(&resolved).map_err(|err| {
        AppError::InvalidInput(format!("Failed to read '{}': {err}", args.path.trim()))
    })?;
    let all_lines: Vec<&str> = text.lines().collect();
    let total_lines = all_lines.len();
    let start_idx = args.start_line.unwrap_or(1).saturating_sub(1).min(total_lines);
    let max_lines = args.max_lines.unwrap_or(400).clamp(1, 500);
    let end_idx = start_idx.saturating_add(max_lines).min(total_lines);
    let sliced = all_lines[start_idx..end_idx].join("\n");

    let (content, truncated, stored_output_id) =
        offload_if_oversized(ctx, "workspace_read_file", &sliced)?;

    record_workspace_trace(
        ctx,
        "workspace_read_file",
        None,
        format!("path={} lines={total_lines} truncated={truncated}", args.path.trim()),
    );

    Ok(WorkspaceReadOutput {
        path: args.path.trim().to_string(),
        content,
        total_lines,
        truncated: truncated || end_idx < total_lines,
        stored_output_id,
    })
}

pub(crate) fn conversation_has_file_edit_grant(ctx: &WorkspaceToolContext<'_>) -> bool {
    if ctx
        .ask_gate
        .has_conversation_rule_grant(ctx.conversation_id, RULE_COLLABORATE_WRITE)
    {
        return true;
    }
    match ctx.store.has_conversation_file_edit_grant(ctx.conversation_id) {
        Ok(granted) => granted,
        Err(err) => {
            tracing::warn!(
                code = "STO-041",
                conversation_id = %ctx.conversation_id,
                error = %err,
                "Failed to read conversation file-edit grant; defaulting to Ask"
            );
            false
        }
    }
}

pub async fn execute_workspace_write_file(
    ctx: &WorkspaceToolContext<'_>,
    args: WorkspaceWriteArgs,
) -> AppResult<WorkspaceWriteOutput> {
    let trimmed = args.path.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput("File path cannot be empty".to_string()));
    }
    let raw = PathBuf::from(trimmed);
    let session_prefixes = ctx.ask_gate.session_allowed_prefixes(ctx.conversation_id);
    let file_edits_granted = conversation_has_file_edit_grant(ctx);
    let verdict = evaluate_workspace_action_with_grants(
        ctx.workspace_root,
        ctx.permission_mode,
        ctx.config,
        &session_prefixes,
        file_edits_granted,
        WorkspaceAction::WriteFile { path: &raw },
    );

    enforce_verdict(ctx, verdict, format!("Write file: {trimmed}")).await?;

    let resolved = resolve_sandboxed_path(ctx.workspace_root, &raw, true)?;
    if let Some(parent) = resolved.parent() {
        std::fs::create_dir_all(parent).map_err(|err| {
            AppError::Internal(format!(
                "Failed to create parent directory for '{trimmed}': {err}"
            ))
        })?;
    }
    let bytes = args.content.as_bytes();
    std::fs::write(&resolved, bytes)
        .map_err(|err| AppError::Internal(format!("Failed to write '{trimmed}': {err}")))?;

    record_workspace_trace(
        ctx,
        "workspace_write_file",
        None,
        format!("path={trimmed} bytes={}", bytes.len()),
    );

    Ok(WorkspaceWriteOutput {
        path: trimmed.to_string(),
        bytes_written: bytes.len(),
        hook_diagnostics: None,
    })
}

/// Shared permission, user-rule, sandbox-availability, and AskGate evaluation for both
/// foreground (`execute_workspace_terminal_exec`) and R11 background terminal commands.
pub(crate) async fn guard_and_build_terminal_policy(
    ctx: &WorkspaceToolContext<'_>,
    cmd: &str,
) -> AppResult<TerminalSandboxPolicy> {
    if cmd.is_empty() {
        return Err(AppError::InvalidInput(
            "Terminal command cannot be empty".to_string(),
        ));
    }

    let session_prefixes = ctx.ask_gate.session_allowed_prefixes(ctx.conversation_id);
    let verdict = evaluate_workspace_action_with_grants(
        ctx.workspace_root,
        ctx.permission_mode,
        ctx.config,
        &session_prefixes,
        false,
        WorkspaceAction::ExecCommand { command: cmd },
    );

    let policy = load_guard_policy_for_target(ctx.store, "terminal");
    let finding = evaluate_user_rules(
        &policy, cmd, None, None, &[format!("Run command: {cmd}")], RiskCategory::HighRiskSsh,
    ).into_iter().max_by_key(|finding| finding.denied_by_policy);
    let verdict = match finding {
        Some(finding) if finding.denied_by_policy => PermissionVerdict::Deny {
            code: "GRD-012",
            reason: finding.summary,
            rule_layer: finding.rule_layer,
            rule_id: finding.matched_rule,
        },
        Some(finding) if !matches!(verdict, PermissionVerdict::Deny { .. }) => PermissionVerdict::Ask {
            reason: finding.summary,
            suggested_prefix: None,
            category: finding.category,
            rule_layer: finding.rule_layer,
            rule_id: finding.matched_rule,
        },
        Some(_) | None => verdict,
    };

    let host = ctx.workspace_host.ok_or_else(|| {
        AppError::coded(
            "WKS-010",
            ErrorClass::UserFixable,
            "Managed local terminal driver is not attached to this runtime",
        )
    })?;

    let sandbox_availability = host.sandbox_availability();
    let (verdict, allow_unsandboxed_once) = match sandbox_availability {
        SandboxAvailability::Available => (verdict, false),
        SandboxAvailability::Unavailable { reason } => {
            tracing::warn!(
                module = "TRM",
                code = "TRM-020",
                run_id = %ctx.run_id,
                conversation_id = %ctx.conversation_id,
                mode = ?ctx.permission_mode,
                reason = %reason,
                "OS sandbox unavailable; requiring Ask confirmation for terminal command even in YOLO/auto mode"
            );
            record_workspace_trace(
                ctx,
                "sandbox_unavailable",
                Some("TRM-020"),
                format!("OS sandbox unavailable ({reason}); forcing Ask confirmation"),
            );
            let upgraded = match verdict {
                deny @ PermissionVerdict::Deny { .. } => deny,
                PermissionVerdict::Allow => PermissionVerdict::Ask {
                    reason: format!(
                        "OS sandbox is unavailable ({reason}); explicit confirmation is required for every command (including YOLO/auto mode)"
                    ),
                    suggested_prefix: None,
                    category: RiskCategory::HighRiskSsh,
                    rule_layer: RuleLayer::Fixed,
                    rule_id: "fixed.sandbox_unavailable".to_string(),
                },
                PermissionVerdict::Ask {
                    reason: existing,
                    category,
                    ..
                } => PermissionVerdict::Ask {
                    reason: format!("OS sandbox is unavailable ({reason}); {existing}"),
                    suggested_prefix: None,
                    category,
                    rule_layer: RuleLayer::Fixed,
                    rule_id: "fixed.sandbox_unavailable".to_string(),
                },
            };
            (upgraded, true)
        }
    };

    enforce_verdict(ctx, verdict, format!("Run command: {cmd}")).await?;

    let mut sandbox_policy = TerminalSandboxPolicy::for_workspace(
        Some(ctx.workspace_root.to_path_buf()),
        None,
        ctx.permission_mode == PermissionMode::Plan,
    );
    sandbox_policy.allow_unsandboxed_once = allow_unsandboxed_once;
    Ok(sandbox_policy)
}

pub async fn execute_workspace_terminal_exec(
    ctx: &WorkspaceToolContext<'_>,
    args: WorkspaceTerminalArgs,
) -> AppResult<TerminalExecResult> {
    let cmd = args.command.trim();
    let sandbox_policy = guard_and_build_terminal_policy(ctx, cmd).await?;
    let host = ctx.workspace_host.ok_or_else(|| {
        AppError::coded(
            "WKS-010",
            ErrorClass::UserFixable,
            "Managed local terminal driver is not attached to this runtime",
        )
    })?;

    let exec_id = format!("term-{}", Uuid::new_v4().simple());
    let req = TerminalExecRequest {
        exec_id: Some(exec_id.clone()),
        conversation_id: Some(ctx.conversation_id.to_string()),
        cwd: Some(ctx.workspace_root.to_string_lossy().to_string()),
        command: cmd.to_string(),
        timeout_secs: args.timeout_secs,
    };

    let sink_for_chunk = Arc::clone(&ctx.sink);
    let exec_id_for_chunk = exec_id.clone();
    let conv_for_chunk = ctx.conversation_id.to_string();
    let on_chunk: TerminalChunkCallback = Arc::new(move |stream, chunk| {
        sink_for_chunk.emit(RunEvent::TerminalStreamChunk(
            TerminalStreamChunkPayload {
                exec_id: exec_id_for_chunk.clone(),
                conversation_id: Some(conv_for_chunk.clone()),
                stream: stream.to_string(),
                chunk: chunk.to_string(),
            },
        ));
    });

    let mut cancel_rx = ctx.cancel_rx.clone();
    if *cancel_rx.borrow() {
        return Err(AppError::Cancelled(format!(
            "Terminal command cancelled before start (exec_id={exec_id})"
        )));
    }

    let bg_task_id = format!("term:{exec_id}");
    let started_at = Utc::now().to_rfc3339();
    let cmd_title: String = format!("$ {}", cmd.chars().take(70).collect::<String>());
    let emit_bg = |status: BackgroundTaskStatus, stage: &str, log_summary: String, progress: Option<u8>| {
        let cancellable = matches!(
            status,
            BackgroundTaskStatus::Queued
                | BackgroundTaskStatus::Running
                | BackgroundTaskStatus::AwaitingApproval
        );
        ctx.sink.emit(RunEvent::BackgroundTaskUpdated(BackgroundTaskInfo {
            task_id: bg_task_id.clone(),
            kind: BackgroundTaskKind::Terminal,
            title: cmd_title.clone(),
            status,
            conversation_id: Some(ctx.conversation_id.to_string()),
            run_id: Some(ctx.run_id.to_string()),
            progress_pct: progress,
            stage: Some(stage.to_string()),
            log_summary,
            started_at: started_at.clone(),
            updated_at: Utc::now().to_rfc3339(),
            cancellable,
        }));
    };
    emit_bg(
        BackgroundTaskStatus::Running,
        "running",
        format!("Running in {}", ctx.workspace_root.display()),
        None,
    );

    let exec_fut = host.exec_terminal_with_policy(&req, &sandbox_policy, Some(on_chunk));
    let mut result = tokio::select! {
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
                    module = "WKS",
                    code = "WKS-012",
                    exec_id = %exec_id,
                    error = %err,
                    "Failed to signal host terminal cancellation"
                );
            }
            emit_bg(
                BackgroundTaskStatus::Cancelled,
                "cancelled",
                "Cancelled by run cancellation".to_string(),
                None,
            );
            return Err(AppError::Cancelled(format!(
                "Terminal command cancelled (exec_id={exec_id})"
            )));
        }
        outcome = exec_fut => match outcome {
            Ok(res) => {
                let (st, stage, pct) = if res.exit_code == 0 {
                    (BackgroundTaskStatus::Completed, "completed", Some(100))
                } else {
                    (BackgroundTaskStatus::Failed, "failed", None)
                };
                emit_bg(st, stage, format!("exit={} ({}ms)", res.exit_code, res.duration_ms), pct);
                res
            }
            Err(err) => {
                let (st, stage) = match err {
                    AppError::Cancelled(_) => (BackgroundTaskStatus::Cancelled, "cancelled"),
                    _ => (BackgroundTaskStatus::Failed, "failed"),
                };
                emit_bg(st, stage, err.to_string(), None);
                return Err(err);
            }
        },
    };

    // Offload oversized combined output into StoredOutput if driver did not already offload it.
    if result.stored_output_id.is_none()
        && result.stdout.chars().count() + result.stderr.chars().count()
            > DEFAULT_STORED_OUTPUT_INLINE_CHARS
    {
        let combined = format!("STDOUT:\n{}\n\nSTDERR:\n{}", result.stdout, result.stderr);
        let (preview_stdout, _, ref_id) =
            offload_if_oversized(ctx, "workspace_terminal_exec", &combined)?;
        result.stdout = preview_stdout;
        result.stored_output_id = ref_id;
    }

    if let Err(err) = ctx
        .store
        .save_terminal_history(Some(ctx.conversation_id), &result)
    {
        tracing::warn!(
            code = "STO-031",
            error = %err,
            "Failed to persist terminal execution history"
        );
    }

    record_workspace_trace(
        ctx,
        "workspace_terminal_exec",
        if result.exit_code == 0 {
            None
        } else {
            Some("TRM-001")
        },
        format!(
            "exec_id={} exit={} ms={} cmd={}",
            result.exec_id, result.exit_code, result.duration_ms, cmd
        ),
    );

    Ok(result)
}

pub(crate) async fn enforce_verdict(
    ctx: &WorkspaceToolContext<'_>,
    verdict: PermissionVerdict,
    summary: String,
) -> AppResult<()> {
    match verdict {
        PermissionVerdict::Allow => Ok(()),
        PermissionVerdict::Deny { code, reason, .. } => {
            record_workspace_trace(ctx, "workspace_permission_denied", Some(code), reason.clone());
            Err(AppError::coded(code, ErrorClass::UserFixable, reason))
        }
        PermissionVerdict::Ask {
            reason,
            suggested_prefix,
            category,
            rule_layer,
            rule_id,
        } => {
            let mut actions_preview = vec![summary.clone()];
            if let Some(ref prefix) = suggested_prefix {
                actions_preview.push(format!("session_prefix:{prefix}"));
            }
            let is_collaborate_write = rule_id == RULE_COLLABORATE_WRITE && rule_layer != RuleLayer::Fixed;
            let req = AskRequest {
                request_id: Uuid::new_v4().to_string(),
                conversation_id: ctx.conversation_id.to_string(),
                space_id: None,
                kind: AskKind::GuardAction,
                category,
                summary,
                why_asked: reason,
                rule_id: Some(rule_id),
                rule_layer: Some(rule_layer),
                matched_snippet: suggested_prefix,
                merged_items: Vec::new(),
                target_url: None,
                actions_preview,
                created_at: Utc::now().to_rfc3339(),
            };
            let mut cancel_rx = ctx.cancel_rx.clone();
            match ctx
                .ask_gate
                .ask_and_wait(Some(ctx.run_id), req, Some(&mut cancel_rx), ctx.sink.as_ref())
                .await
            {
                AskOutcome::Approved { decision, .. } => {
                    if is_collaborate_write
                        && matches!(decision, kernel::AskDecision::ApproveForConversation)
                    {
                        if let Err(err) = ctx
                            .store
                            .grant_conversation_file_edit(ctx.conversation_id)
                        {
                            tracing::warn!(
                                code = "STO-042",
                                conversation_id = %ctx.conversation_id,
                                error = %err,
                                "Failed to persist conversation file-edit grant"
                            );
                        }
                    }
                    Ok(())
                }
                AskOutcome::Denied { error, .. } => Err(error),
                AskOutcome::Cancelled => Err(AppError::Cancelled(
                    "Workspace action cancelled while awaiting approval".to_string(),
                )),
            }
        }
    }
}

pub(crate) fn offload_if_oversized(
    ctx: &WorkspaceToolContext<'_>,
    source: &str,
    raw: &str,
) -> AppResult<(String, bool, Option<String>)> {
    let char_count = raw.chars().count();
    if char_count <= DEFAULT_STORED_OUTPUT_INLINE_CHARS {
        return Ok((raw.to_string(), false, None));
    }
    let ref_id = format!("ref_wks_{}", Uuid::new_v4().simple());
    let preview: String = raw.chars().take(DEFAULT_STORED_OUTPUT_INLINE_CHARS).collect();
    let saved = ctx.store.save_stored_output_for_conversation(
        Some(ctx.conversation_id),
        &StoredOutput {
            ref_id: ref_id.clone(),
            source: source.to_string(),
            preview: preview.clone(),
            content: raw.to_string(),
            total_chars: char_count,
            created_at: Utc::now().to_rfc3339(),
        },
    )?;
    Ok((
        format!(
            "{preview}\n\n[Output truncated at {DEFAULT_STORED_OUTPUT_INLINE_CHARS}/{char_count} chars; full content stored as {}]",
            saved.ref_id
        ),
        true,
        Some(saved.ref_id),
    ))
}

pub(crate) fn record_workspace_trace(
    ctx: &WorkspaceToolContext<'_>,
    event: &str,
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
        event: event.to_string(),
        error_code: error_code.map(ToString::to_string),
        summary,
    }) {
        tracing::warn!(
            code = "TRC-002",
            error = %err,
            event,
            "Failed to record workspace tool run_trace"
        );
    }
}

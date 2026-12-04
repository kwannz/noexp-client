//! 职责：管理全局（`<data_dir>/hooks.json`）与工作区（`.noexp/hooks.json`）生命周期钩子解析、SHA-256 审批及 R10 `pre_commit` 沙箱执行。
//! 边界与依赖：位于 `crates/core/src/guard`（Layer 0），仅依赖 `kernel` 与同层 `guard` 模块，通过 `WorkspaceHost::exec_terminal_with_policy` 在 OS 沙箱内派生子进程。
//! 核心不变量/约束：未审批的工作区钩子绝不自动执行（防 TOCTOU）；`Plan` 模式拒绝 `GitCommit`（`PRM-012`）；递归环境变量激活时跳过防死循环；每事件最多执行 3 条且超时上限 60 秒。

use std::fs;
use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use serde::Deserialize;
use tokio::sync::watch;
use uuid::Uuid;

use crate::guard::mode_policy::{mode_allows, require_mode_capability, ModeCapability};
use crate::guard::rules::evaluate_user_rules;
use crate::guard::user_rules::load_guard_policy_for_target;
use crate::guard::{
    check_fixed_command_baseline, evaluate_workspace_action, matches_any_command_prefix,
    resolve_sandboxed_path, AskGate, AskOutcome, PermissionVerdict, WorkspaceAction,
};
use kernel::{
    sha256_hex, AppError, AppResult, AskKind, AskRequest, ErrorClass, EventSink, GlobalConfig,
    PermissionMode, RiskCategory, RuleLayer, RunErrorPayload, RunEvent, RunTraceEvent,
    SandboxAvailability, Store, TerminalExecRequest, TerminalExecResult, TerminalSandboxPolicy,
    WorkspaceHost,
};

const WORKSPACE_HOOKS_REL_PATH: &str = ".noexp/hooks.json";
pub const MAX_HOOK_TIMEOUT_SECS: u32 = 60;
pub const DEFAULT_HOOK_TIMEOUT_SECS: u32 = 30;
pub const MAX_HOOKS_PER_EVENT: usize = 3;
const MAX_HOOK_CONFIG_BYTES: u64 = 256 * 1024;
const MAX_HOOK_OUTPUT_CHARS: usize = 2_400;
const HOOK_OUTPUT_TRUNCATED_MARKER: &str = "\n...[hook output truncated]";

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HookEventKind {
    PreTool,
    PostEdit,
    PostTurn,
    PreCommit,
}

impl HookEventKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::PreTool => "pre_tool",
            Self::PostEdit => "post_edit",
            Self::PostTurn => "post_turn",
            Self::PreCommit => "pre_commit",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pre_tool" | "pretool" => Some(Self::PreTool),
            "post_edit" | "postedit" => Some(Self::PostEdit),
            "post_turn" | "postturn" => Some(Self::PostTurn),
            "pre_commit" | "precommit" => Some(Self::PreCommit),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
struct ParsedHook {
    source: &'static str,
    event: HookEventKind,
    command: String,
    glob: Option<String>,
    timeout_secs: u32,
}

#[derive(Debug, Clone)]
struct WorkspaceHookFile {
    sha256: String,
    approved: bool,
    hooks: Vec<ParsedHook>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHookEntry {
    #[serde(default)]
    event: Option<String>,
    command: String,
    #[serde(default)]
    glob: Option<String>,
    #[serde(default, alias = "timeout_secs")]
    timeout_secs: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawHooksFile {
    #[serde(default)]
    hooks: Vec<RawHookEntry>,
    #[serde(default, alias = "pre_tool")]
    pre_tool: Vec<RawHookEntry>,
    #[serde(default, alias = "post_edit")]
    post_edit: Vec<RawHookEntry>,
    #[serde(default, alias = "post_turn")]
    post_turn: Vec<RawHookEntry>,
    #[serde(default, alias = "pre_commit")]
    pre_commit: Vec<RawHookEntry>,
}

enum HookRunOutcome {
    Executed(TerminalExecResult),
    Blocked { code: &'static str, reason: String },
}

fn clip_hook_chars(text: &str, max_chars: usize, marker: &str) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let keep = max_chars.saturating_sub(marker.chars().count());
    let prefix: String = text.chars().take(keep).collect();
    format!("{prefix}{marker}")
}

fn canonical_workspace_key(workspace_root: &Path) -> String {
    let resolved =
        fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());
    let raw = resolved.to_string_lossy();
    let stripped = match raw.strip_prefix(r"\\?\") {
        Some(rest) => rest,
        None => raw.as_ref(),
    };
    stripped.trim().to_string()
}

fn load_global_hooks(data_dir: &Path) -> AppResult<Vec<ParsedHook>> {
    let path = data_dir.join("hooks.json");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let meta = fs::metadata(&path).map_err(|err| {
        AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!(
                "Failed to inspect global hooks.json '{}': {err}",
                path.display()
            ),
        )
    })?;
    if meta.len() > MAX_HOOK_CONFIG_BYTES {
        return Err(AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!("Global hooks.json exceeds size limit ({MAX_HOOK_CONFIG_BYTES} bytes)"),
        ));
    }
    let raw_bytes = fs::read(&path).map_err(|err| {
        AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!(
                "Failed to read global hooks.json '{}': {err}",
                path.display()
            ),
        )
    })?;
    parse_hooks_bytes(&raw_bytes, "global")
}

fn load_workspace_hooks(
    store: &dyn Store,
    workspace_root: &Path,
) -> AppResult<Option<WorkspaceHookFile>> {
    let raw_rel = Path::new(WORKSPACE_HOOKS_REL_PATH);
    let candidate = workspace_root.join(raw_rel);
    if !candidate.exists() && fs::symlink_metadata(&candidate).is_err() {
        return Ok(None);
    }
    let resolved = resolve_sandboxed_path(workspace_root, raw_rel, false)?;
    let meta = fs::metadata(&resolved).map_err(|err| {
        AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!("Failed to inspect {WORKSPACE_HOOKS_REL_PATH}: {err}"),
        )
    })?;
    if !meta.is_file() {
        return Ok(None);
    }
    if meta.len() > MAX_HOOK_CONFIG_BYTES {
        return Err(AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!(
                "{WORKSPACE_HOOKS_REL_PATH} exceeds size limit ({MAX_HOOK_CONFIG_BYTES} bytes)"
            ),
        ));
    }
    let raw_bytes = fs::read(&resolved).map_err(|err| {
        AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!("Failed to read {WORKSPACE_HOOKS_REL_PATH}: {err}"),
        )
    })?;
    let sha256 = sha256_hex(&raw_bytes);
    let hooks = parse_hooks_bytes(&raw_bytes, "workspace")?;
    let key = canonical_workspace_key(workspace_root);
    let approved = store.get_hook_approval(&key)?.as_deref() == Some(sha256.as_str());
    Ok(Some(WorkspaceHookFile {
        sha256,
        approved,
        hooks,
    }))
}

fn parse_hooks_bytes(raw_bytes: &[u8], source: &'static str) -> AppResult<Vec<ParsedHook>> {
    let text = std::str::from_utf8(raw_bytes).map_err(|err| {
        AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!("Invalid UTF-8 in {source} hooks.json: {err}"),
        )
    })?;
    let parsed: RawHooksFile = serde_json::from_str(text).map_err(|err| {
        AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!("Invalid JSON in {source} hooks.json: {err}"),
        )
    })?;

    let mut out = Vec::new();
    for entry in parsed.hooks {
        let Some(ev_name) = entry.event.as_deref() else {
            return Err(AppError::coded(
                "HOK-004",
                ErrorClass::UserFixable,
                format!("Hook entry in {source} hooks.json is missing required 'event' field"),
            ));
        };
        let Some(event) = HookEventKind::parse(ev_name) else {
            return Err(AppError::coded(
                "HOK-004",
                ErrorClass::UserFixable,
                format!("Unsupported hook event '{ev_name}' in {source} hooks.json"),
            ));
        };
        out.push(normalize_hook_entry(entry, event, source)?);
    }
    for (event, entries) in [
        (HookEventKind::PreTool, parsed.pre_tool),
        (HookEventKind::PostEdit, parsed.post_edit),
        (HookEventKind::PostTurn, parsed.post_turn),
        (HookEventKind::PreCommit, parsed.pre_commit),
    ] {
        for entry in entries {
            out.push(normalize_hook_entry(entry, event, source)?);
        }
    }
    Ok(out)
}

fn normalize_hook_entry(
    entry: RawHookEntry,
    event: HookEventKind,
    source: &'static str,
) -> AppResult<ParsedHook> {
    let command = entry.command.trim().to_string();
    if command.is_empty() {
        return Err(AppError::coded(
            "HOK-004",
            ErrorClass::UserFixable,
            format!("Hook command in {source} hooks.json cannot be empty"),
        ));
    }
    let glob = entry
        .glob
        .map(|g| g.trim().to_string())
        .filter(|g| !g.is_empty());
    let timeout_secs = entry
        .timeout_secs
        .unwrap_or(DEFAULT_HOOK_TIMEOUT_SECS)
        .clamp(1, MAX_HOOK_TIMEOUT_SECS);
    Ok(ParsedHook {
        source,
        event,
        command,
        glob,
        timeout_secs,
    })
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

/// Runs matching `pre_commit` hooks before R10 `git commit` (M21 / R16).
pub async fn run_pre_commit_hooks(
    ctx: &HookExecutionContext<'_>,
    files: &[String],
) -> AppResult<()> {
    require_mode_capability(ctx.permission_mode, ModeCapability::GitCommit)?;
    if kernel::env::HOOK_ACTIVE.get()? {
        record_hook_trace(
            ctx,
            "pre_commit",
            None,
            format!(
                "skipped: {}=1 recursion guard (files={})",
                kernel::env::HOOK_ACTIVE.name,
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

    let hooks = collect_runnable_hooks(ctx, HookEventKind::PreCommit).await?;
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
        module_path: Some("core::guard::hooks".to_string()),
        seq: None,
        error_class: None,
    }));
}

async fn collect_runnable_hooks(
    ctx: &HookExecutionContext<'_>,
    event: HookEventKind,
) -> AppResult<Vec<ParsedHook>> {
    let mut runnable = Vec::new();
    if let Some(dir) = ctx.data_dir {
        match load_global_hooks(dir) {
            Ok(global_hooks) => {
                runnable.extend(global_hooks.into_iter().filter(|h| h.event == event));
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
            .filter(|h| h.event == event)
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
                    format!("source={} user_denied cmd={}", hook.source, redacted),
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
        (false, true) => {
            clip_hook_chars(stdout, MAX_HOOK_OUTPUT_CHARS, HOOK_OUTPUT_TRUNCATED_MARKER)
        }
        (true, false) => {
            clip_hook_chars(stderr, MAX_HOOK_OUTPUT_CHARS, HOOK_OUTPUT_TRUNCATED_MARKER)
        }
        (false, false) => clip_hook_chars(
            &format!("{stdout}\n{stderr}"),
            MAX_HOOK_OUTPUT_CHARS,
            HOOK_OUTPUT_TRUNCATED_MARKER,
        ),
    }
}

fn redact_hook_command(cmd: &str) -> String {
    let one_line = cmd.split_whitespace().collect::<Vec<_>>().join(" ");
    clip_hook_chars(
        &kernel::redact(&one_line),
        160,
        HOOK_OUTPUT_TRUNCATED_MARKER,
    )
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

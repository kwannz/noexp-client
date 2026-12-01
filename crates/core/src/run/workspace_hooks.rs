//! Workspace tool mounting & execution hooks for `HarnessRunner` and delegated sub-runs.
//! Keeps `runner.rs` well under the 1,000-line ceiling (Rule 10).

use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::watch;

use kernel::{
    AppError, AppResult, Conversation, EventSink, Store, ToolCallRequest, WorkspaceHost,
};

use crate::guard::ApprovalGate;
use crate::tools::browser_ssh::ToolExecOutcome;
use crate::tools::delegate::BuiltInRole;
use crate::tools::spec::{workspace_tool_specs, ToolSpec};
use crate::tools::{
    execute_workspace_read_file, execute_workspace_terminal_exec, execute_workspace_write_file,
    WorkspaceReadArgs, WorkspaceTerminalArgs, WorkspaceToolContext, WorkspaceWriteArgs,
};

pub(crate) fn is_workspace_tool_name(name: &str) -> bool {
    matches!(
        name,
        "workspace_read_file" | "workspace_write_file" | "workspace_terminal_exec"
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

/// Enforces role-level workspace tool eligibility for delegated sub-agents.
/// Read-only inspection/verification roles (`Verifier`, `Researcher`, `ResearchScientist`)
/// may only read files; write & terminal execution remain restricted to engineering/build roles.
pub(crate) fn is_workspace_tool_allowed_for_role(role: BuiltInRole, tool_name: &str) -> bool {
    match (role, tool_name) {
        (
            BuiltInRole::Builder | BuiltInRole::SoftwareEngineer | BuiltInRole::General,
            "workspace_read_file" | "workspace_write_file" | "workspace_terminal_exec",
        ) => true,
        (
            BuiltInRole::Operator | BuiltInRole::OperationsSpecialist,
            "workspace_read_file" | "workspace_terminal_exec",
        ) => true,
        (
            BuiltInRole::Verifier | BuiltInRole::Researcher | BuiltInRole::ResearchScientist,
            "workspace_read_file",
        ) => true,
        _ => false,
    }
}

/// Returns workspace tool declarations for the active conversation.
/// Unbound conversations receive zero workspace tools so existing non-workspace
/// runs and delegation specs remain completely unchanged.
pub(crate) fn workspace_specs_for_conversation(
    conv: &Conversation,
    child_role: Option<BuiltInRole>,
) -> Vec<ToolSpec> {
    if resolve_active_workspace_dir(conv).is_none() {
        return Vec::new();
    }
    let all = workspace_tool_specs();
    match child_role {
        None => all,
        Some(role) => all
            .into_iter()
            .filter(|spec| is_workspace_tool_allowed_for_role(role, spec.name))
            .collect(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_workspace_agent_tool(
    tc: &ToolCallRequest,
    store: &dyn Store,
    ask_gate: &ApprovalGate,
    workspace_host: Option<&dyn WorkspaceHost>,
    conversation_id: &str,
    run_id: &str,
    sink: Arc<dyn EventSink>,
    cancel_rx: watch::Receiver<bool>,
) -> AppResult<ToolExecOutcome> {
    if *cancel_rx.borrow() {
        return Ok(ToolExecOutcome::Cancelled(None));
    }
    let conv = store.get_conversation(conversation_id)?;
    let Some(workspace_root) = resolve_active_workspace_dir(&conv) else {
        return Err(AppError::InvalidInput(
            "No local workspace is bound to this conversation. Bind a project directory first."
                .to_string(),
        ));
    };
    let config = store.get_config()?;
    let ctx = WorkspaceToolContext {
        workspace_root: &workspace_root,
        conversation_id,
        run_id,
        permission_mode: conv.permission_mode,
        config: &config,
        store,
        ask_gate,
        workspace_host,
        sink,
        cancel_rx,
    };

    let result = match tc.name.as_str() {
        "workspace_read_file" => {
            let args: WorkspaceReadArgs = serde_json::from_str(&tc.arguments).map_err(|err| {
                AppError::InvalidInput(format!("Invalid workspace_read_file arguments: {err}"))
            })?;
            let out = execute_workspace_read_file(&ctx, args)?;
            serde_json::to_string(&out).map_err(AppError::from)
        }
        "workspace_write_file" => {
            let args: WorkspaceWriteArgs = serde_json::from_str(&tc.arguments).map_err(|err| {
                AppError::InvalidInput(format!("Invalid workspace_write_file arguments: {err}"))
            })?;
            let out = execute_workspace_write_file(&ctx, args).await?;
            serde_json::to_string(&out).map_err(AppError::from)
        }
        "workspace_terminal_exec" => {
            let args: WorkspaceTerminalArgs =
                serde_json::from_str(&tc.arguments).map_err(|err| {
                    AppError::InvalidInput(format!(
                        "Invalid workspace_terminal_exec arguments: {err}"
                    ))
                })?;
            let out = execute_workspace_terminal_exec(&ctx, args).await?;
            serde_json::to_string(&out).map_err(AppError::from)
        }
        other => Err(AppError::InvalidInput(format!(
            "Unknown workspace tool '{other}'"
        ))),
    };

    match result {
        Ok(json_out) => Ok(ToolExecOutcome::Output(json_out)),
        Err(AppError::Cancelled(msg)) => Ok(ToolExecOutcome::Cancelled(Some(msg))),
        Err(err) => Err(err),
    }
}

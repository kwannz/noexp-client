//! Workspace tool execution resolves the directory before choosing its resource lock.
use kernel::{AppError, AppResult, EventSink, ToolCallRequest};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

use crate::guard::grounding::{check_read_before_edit, RunGroundingLedger};
use crate::guard::mode_policy::{mode_allows, ModeCapability};
use crate::guard::workspace_files::{text_path, WorkspaceDirectory};
use crate::run::concurrency::{
    extract_resource_lock_key_scoped, run_with_optional_resource_lock, ResourceLockScope,
};
use crate::run::hooks::{run_post_edit_hooks, run_pre_tool_hooks, HookExecutionContext};
use crate::run::RunEngine;
use crate::tools::browser_ssh::ToolExecOutcome;
use crate::tools::workspace_tools::{
    authorize_workspace_write, execute_authorized_terminal, guard_and_build_terminal_policy,
    write_authorized_file,
};
use crate::tools::{
    execute_workspace_edit_file, execute_workspace_glob, execute_workspace_grep,
    execute_workspace_read_file, WorkspaceEditArgs, WorkspaceGlobArgs, WorkspaceGrepArgs,
    WorkspaceReadArgs, WorkspaceTerminalArgs, WorkspaceToolContext, WorkspaceWriteArgs,
};

#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_workspace_agent_tool_in(
    tc: &ToolCallRequest,
    engine: &RunEngine,
    workspace_root_override: Option<&Path>,
    grounding_ledger: &Arc<Mutex<RunGroundingLedger>>,
    conversation_id: &str,
    run_id: &str,
    sink: Arc<dyn EventSink>,
    cancel_rx: watch::Receiver<bool>,
) -> AppResult<ToolExecOutcome> {
    let store = engine.store.as_ref();
    let ask_gate = engine.approvals.as_ref();
    let workspace_host = engine.workspace_host.as_deref();
    let data_dir = engine.data_dir.as_deref();
    if *cancel_rx.borrow() {
        return Ok(ToolExecOutcome::Cancelled(None));
    }
    let conv = store.get_conversation(conversation_id)?;
    let workspace_root = match workspace_root_override {
        Some(path) => path.to_owned(),
        None => engine.workspace_target(&conv, None)?,
    };
    let lock = extract_resource_lock_key_scoped(
        tc,
        &ResourceLockScope {
            conversation_id,
            browser_space_id: None,
            browser_page_label: None,
            workspace_write_root: Some(text_path(&workspace_root)?),
            default_palace_id: None,
        },
    );
    run_with_optional_resource_lock(
        engine.resource_locks().clone(),
        Some(run_id.to_owned()),
        lock,
        async {
            let activate = || async {
                if *cancel_rx.borrow() {
                    return Err(AppError::Cancelled(
                        "Workspace action cancelled before activation".into(),
                    ));
                }
                match workspace_root_override {
                    Some(path) => {
                        WorkspaceDirectory::open(path, true)?;
                        Ok(())
                    }
                    None => {
                        engine
                            .activate_workspace_target(
                                conversation_id,
                                conv.permission_mode,
                                &workspace_root,
                                sink.as_ref(),
                            )
                            .await
                    }
                }
            };
            let unbound = workspace_root_override.is_none() && conv.workspace_root.is_none();
            let config = store.get_config()?;
            let hook_ctx = HookExecutionContext {
                workspace_root: &workspace_root,
                data_dir,
                conversation_id,
                run_id,
                permission_mode: conv.permission_mode,
                config: &config,
                store,
                ask_gate,
                workspace_host,
                sink: Arc::clone(&sink),
                cancel_rx: cancel_rx.clone(),
            };
            let ctx = WorkspaceToolContext {
                workspace_root: &workspace_root,
                conversation_id,
                run_id,
                permission_mode: conv.permission_mode,
                config: &config,
                store,
                ask_gate,
                workspace_host,
                sink: Arc::clone(&sink),
                cancel_rx: cancel_rx.clone(),
            };

            let ledger = || {
                grounding_ledger.lock().map_err(|err| {
                    AppError::Internal(format!("Cannot access run grounding ledger: {err}"))
                })
            };
            let result = match tc.name.as_str() {
                "workspace_read_file" => {
                    let args: WorkspaceReadArgs =
                        serde_json::from_str(&tc.arguments).map_err(|err| {
                            AppError::InvalidInput(format!(
                                "Invalid workspace_read_file arguments: {err}"
                            ))
                        })?;
                    let path_copy = args.path.clone();
                    activate().await?;
                    let out = execute_workspace_read_file(&ctx, args)?;
                    let mut guard = ledger()?;
                    if let Err(err) = guard.record_read_file(&workspace_root, Path::new(&path_copy))
                    {
                        tracing::warn!(
                            code = "GRD-041",
                            path = %path_copy,
                            error = %err,
                            "Failed to record read_file in RunGroundingLedger"
                        );
                    }
                    serde_json::to_string(&out).map_err(AppError::from)
                }
                "workspace_glob" => {
                    let args: WorkspaceGlobArgs =
                        serde_json::from_str(&tc.arguments).map_err(|err| {
                            AppError::InvalidInput(format!(
                                "Invalid workspace_glob arguments: {err}"
                            ))
                        })?;
                    // Intentionally does NOT record matched files in RunGroundingLedger (M19 / R13a).
                    activate().await?;
                    let out = execute_workspace_glob(&ctx, args)?;
                    serde_json::to_string(&out).map_err(AppError::from)
                }
                "workspace_grep" => {
                    let args: WorkspaceGrepArgs =
                        serde_json::from_str(&tc.arguments).map_err(|err| {
                            AppError::InvalidInput(format!(
                                "Invalid workspace_grep arguments: {err}"
                            ))
                        })?;
                    // Intentionally does NOT record matched files in RunGroundingLedger (M19 / R13a).
                    activate().await?;
                    let out = execute_workspace_grep(&ctx, args)?;
                    serde_json::to_string(&out).map_err(AppError::from)
                }
                "workspace_edit_file" => {
                    let args: WorkspaceEditArgs =
                        serde_json::from_str(&tc.arguments).map_err(|err| {
                            AppError::InvalidInput(format!(
                                "Invalid workspace_edit_file arguments: {err}"
                            ))
                        })?;
                    if unbound {
                        if !mode_allows(conv.permission_mode, ModeCapability::FileWrite) {
                            authorize_workspace_write(&ctx, &args.path, true).await?;
                        }
                        return Err(AppError::NotFound(format!(
                            "The new workspace has no file to edit: {}",
                            args.path
                        )));
                    }
                    activate().await?;
                    run_pre_tool_hooks(&hook_ctx, "workspace_edit_file").await?;
                    let mut out =
                        execute_workspace_edit_file(&ctx, grounding_ledger.as_ref(), args).await?;
                    out.hook_diagnostics = run_post_edit_hooks(&hook_ctx, &out.path).await;
                    serde_json::to_string(&out).map_err(AppError::from)
                }
                "workspace_write_file" => {
                    let args: WorkspaceWriteArgs =
                        serde_json::from_str(&tc.arguments).map_err(|err| {
                            AppError::InvalidInput(format!(
                                "Invalid workspace_write_file arguments: {err}"
                            ))
                        })?;
                    let path_copy = args.path.clone();
                    authorize_workspace_write(&ctx, &args.path, unbound).await?;
                    activate().await?;
                    run_pre_tool_hooks(&hook_ctx, "workspace_write_file").await?;
                    {
                        let guard = ledger()?;
                        check_read_before_edit(&guard, &workspace_root, Path::new(&path_copy))?;
                    }
                    let mut out = write_authorized_file(&ctx, args)?;
                    {
                        let mut guard = ledger()?;
                        if let Err(err) =
                            guard.record_edited_file(&workspace_root, Path::new(&path_copy))
                        {
                            tracing::warn!(
                                code = "GRD-042",
                                path = %path_copy,
                                error = %err,
                                "Failed to record edited_file in RunGroundingLedger"
                            );
                        }
                    }
                    out.hook_diagnostics = run_post_edit_hooks(&hook_ctx, &out.path).await;
                    serde_json::to_string(&out).map_err(AppError::from)
                }
                "workspace_terminal_exec" => {
                    let args: WorkspaceTerminalArgs =
                        serde_json::from_str(&tc.arguments).map_err(|err| {
                            AppError::InvalidInput(format!(
                                "Invalid workspace_terminal_exec arguments: {err}"
                            ))
                        })?;
                    let policy = guard_and_build_terminal_policy(&ctx, args.command.trim()).await?;
                    activate().await?;
                    run_pre_tool_hooks(&hook_ctx, "workspace_terminal_exec").await?;
                    let cmd_copy = args.command.clone();
                    if args.background {
                        let started = engine.background_cmds.start_command(
                            engine,
                            conversation_id,
                            run_id,
                            &workspace_root,
                            cmd_copy.trim(),
                            args.watch_regex.as_deref(),
                            args.timeout_secs,
                            policy,
                            Arc::clone(&ctx.sink),
                        )?;
                        serde_json::to_string(&started).map_err(AppError::from)
                    } else {
                        let out = execute_authorized_terminal(&ctx, args, policy).await?;
                        let mut guard = ledger()?;
                        let stdout_tail: String = out.stdout.trim().chars().take(600).collect();
                        let stderr_tail: String = out.stderr.trim().chars().take(600).collect();
                        let receipt_summary = format!(
                            "exit={} ms={} {} {}",
                            out.exit_code, out.duration_ms, stdout_tail, stderr_tail
                        );
                        guard.record_command_result(&cmd_copy, out.exit_code, &receipt_summary);
                        serde_json::to_string(&out).map_err(AppError::from)
                    }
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
        },
    )
    .await
}

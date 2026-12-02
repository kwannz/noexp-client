//! Unified static command dispatch table shared by both `desktop` and `server` shells (M12 #4).
//!
//! Every command is declared in exactly ONE place (`command_table!`), validated for zero
//! duplicate command names at startup (`assert_command_table_unique`), and dispatched through
//! `dispatch_command` / `dispatch_raw_command`.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use serde_json::Value;

use kernel::{AppError, AppResult, EventSink};
use crate::Command;

use crate::wiring::AppContext;

pub type CommandFuture<'a> = Pin<Box<dyn Future<Output = AppResult<Value>> + Send + 'a>>;
pub type CommandHandler = fn(&AppContext, Command, Arc<dyn EventSink>) -> CommandFuture<'_>;

pub struct CommandEntry {
    pub name: &'static str,
    pub handler: CommandHandler,
    available_over_http: bool,
}

impl CommandEntry {
    const fn desktop_only(mut self) -> Self {
        self.available_over_http = false;
        self
    }
}

#[derive(Clone, Copy)]
enum CommandSource {
    Native,
    Http,
}

fn command_variant_mismatch(expected: &str, actual: &str) -> AppError {
    AppError::bug(
        "APP-011",
        format!(
            "Command dispatch table mismatch: expected '{expected}', received '{actual}'"
        ),
        file!(),
        line!(),
    )
}

/// Builds one `CommandEntry`. `direct` handlers run on the caller's async task;
/// `blocking` handlers move to `spawn_blocking` because they hold SQLite for long reads.
macro_rules! command_entry {
    (direct $name:literal, $pat:pat => |$ctx:ident $(, $sink:ident)?| $body:expr) => {
        CommandEntry {
            name: $name,
            available_over_http: true,
            handler: |$ctx, cmd, _sink| {
                Box::pin(async move {
                    $(let $sink = _sink;)?
                    match cmd {
                        $pat => Ok(serde_json::to_value($body)?),
                        other => Err(command_variant_mismatch($name, command_name(&other))),
                    }
                })
            },
        }
    };
    (blocking $name:literal, $pat:pat => |$ctx:ident| $body:expr) => {
        CommandEntry {
            name: $name,
            available_over_http: true,
            handler: |$ctx, cmd, _sink| {
                let ctx_owned = $ctx.clone();
                Box::pin(async move {
                    let result = tokio::task::spawn_blocking(move || -> AppResult<Value> {
                        let $ctx = &ctx_owned;
                        match cmd {
                            $pat => Ok(serde_json::to_value($body)?),
                            other => Err(command_variant_mismatch($name, command_name(&other))),
                        }
                    })
                    .await
                    .map_err(|err| {
                        AppError::Internal(format!(
                            "Blocking SQLite task '{}' panicked or cancelled: {err}",
                            $name
                        ))
                    })?;
                    result
                })
            },
        }
    };
}

/// The single declaration of every command (GOV-002). Each line produces both the
/// variant-to-name mapping used by typed dispatch and the `COMMAND_TABLE` entry used by
/// raw dispatch, so a command's wire name is written once next to its handler.
macro_rules! command_table {
    ($(
        $kind:ident $name:literal, $variant:ident { $($fields:tt)* }
            => |$ctx:ident $(, $sink:ident)?| $body:expr $(, $flag:ident)? ;
    )*) => {
        fn command_name(cmd: &Command) -> &'static str {
            match cmd {
                $(Command::$variant { .. } => $name,)*
            }
        }

        /// Single authoritative static registry of all commands supported by noexp (`desktop` + `server`).
        pub static COMMAND_TABLE: &[CommandEntry] = &[
            $(
                command_entry!($kind $name, Command::$variant { $($fields)* } => |$ctx $(, $sink)?| $body)
                    $(.$flag())?,
            )*
        ];
    };
}

command_table! {
    direct "get_computer_status", GetComputerStatus {} => |ctx| ctx.get_computer_status().await?, desktop_only;
    direct "list_computer_windows", ListComputerWindows { app } => |ctx| ctx.list_computer_windows(app.as_deref()).await?, desktop_only;
    direct "snapshot_computer", SnapshotComputer { req } => |ctx, sink| ctx.snapshot_computer(req, sink).await?, desktop_only;
    direct "capture_computer_screenshot", CaptureComputerScreenshot { req } => |ctx, sink| ctx.capture_computer_screenshot(req, sink).await?, desktop_only;
    direct "execute_computer_action", ExecuteComputerAction { conversation_id, req } => |ctx, sink| ctx.execute_computer_action(conversation_id.as_deref(), req, sink).await?, desktop_only;
    direct "stop_computer_control", StopComputerControl {} => |ctx| ctx.stop_computer_control().await?, desktop_only;
    // --- Core Config, Models, Conversations & Runs ---
    direct "get_config", GetConfig {} => |ctx| ctx.get_config()?;
    direct "save_config", SaveConfig { config } => |ctx| ctx.save_config(&config)?;
    direct "list_models", ListModels {} => |ctx| ctx.list_models().await?;
    direct "sync_gateway_models", SyncGatewayModels {} => |ctx| ctx.sync_gateway_models().await?;
    direct "test_gateway_connection", TestGatewayConnection { config } => |ctx| ctx.test_gateway_connection(&config).await?;
    direct "list_skills", ListSkills {} => |ctx| ctx.list_skills()?;
    blocking "list_conversations", ListConversations { query } => |ctx| ctx.list_conversations(query.as_deref())?;
    direct "create_conversation", CreateConversation { title, active_model, skill_id, workspace_root } => |ctx| match workspace_root.as_deref() {
        Some(root) => ctx.create_conversation_in_workspace(title, active_model, skill_id, root)?,
        None => ctx.create_conversation(title, active_model, skill_id)?,
    };
    direct "rename_conversation", RenameConversation { conversation_id, title } => |ctx| ctx.rename_conversation(&conversation_id, &title)?;
    direct "update_conversation_model", UpdateConversationModel { conversation_id, model } => |ctx| ctx.update_conversation_model(&conversation_id, &model)?;
    direct "update_conversation_skill", UpdateConversationSkill { conversation_id, skill_id } => |ctx| ctx.update_conversation_skill(&conversation_id, skill_id.as_deref())?;
    direct "compact_conversation", CompactConversation { conversation_id } => |ctx| ctx.compact_conversation(&conversation_id).await?;
    direct "delete_conversation", DeleteConversation { conversation_id } => |ctx| ctx.delete_conversation(&conversation_id).await?;
    blocking "get_conversation_tree", GetConversationTree { conversation_id } => |ctx| ctx.get_conversation_tree(&conversation_id)?;
    blocking "save_conversation_draft", SaveConversationDraft { conversation_id, text, expected_revision } => |ctx| ctx.store.save_conversation_draft(&conversation_id, &text, expected_revision)?;
    blocking "switch_branch", SwitchBranch { conversation_id, parent_id, child_id } => |ctx| ctx.switch_branch(&conversation_id, &parent_id, &child_id)?;
    blocking "fork_conversation", ForkConversation { conversation_id, from_message_id } => |ctx| ctx.fork_conversation(&conversation_id, from_message_id.as_deref())?;
    direct "set_message_muted", SetMessageMuted { conversation_id, message_id, muted } => |ctx| ctx.set_message_muted(&conversation_id, &message_id, muted)?;
    blocking "get_token_budget", GetTokenBudget { conversation_id } => |ctx| ctx.get_token_budget(&conversation_id)?;
    direct "list_compaction_segments", ListCompactionSegments { conversation_id } => |ctx| ctx.list_compaction_segments(&conversation_id)?;
    direct "restore_compacted_segment", RestoreCompactedSegment { conversation_id, segment_id } => |ctx| ctx.restore_compacted_segment(&conversation_id, &segment_id)?;
    direct "fetch_stored_output", FetchStoredOutput { ref_id, conversation_id } => |ctx| ctx.fetch_stored_output(&ref_id, conversation_id.as_deref())?;
    direct "enhance_prompt", EnhancePrompt { raw_prompt, skill_id, model_id } => |ctx| ctx.enhance_prompt(&raw_prompt, skill_id.as_deref(), model_id.as_deref()).await?;
    direct "send_message", SendMessage { req } => |ctx, sink| ctx.send_message(req, Arc::clone(&sink))?;
    direct "retry_message_with_model", RetryMessageWithModel { req } => |ctx, sink| ctx.retry_message_with_model(req, Arc::clone(&sink))?;
    direct "cancel_run", CancelRun { run_id } => |ctx| ctx.cancel_run(&run_id);
    blocking "list_group_bots", ListGroupBots { conversation_id } => |ctx| ctx.list_group_bots(&conversation_id)?;
    direct "save_group_bots", SaveGroupBots { conversation_id, bots } => |ctx| ctx.save_group_bots(&conversation_id, bots).await?;
    direct "send_group_message", SendGroupMessage { req } => |ctx, sink| ctx.send_group_message(req, Arc::clone(&sink))?;
    direct "cancel_group_round", CancelGroupRound { round_id } => |ctx| ctx.cancel_group_round(&round_id);
    // --- Browser, Approvals, SSH & Diagnostics ---
    direct "list_browser_spaces", ListBrowserSpaces {} => |ctx| ctx.list_browser_spaces().await?;
    direct "allocate_browser_space", AllocateBrowserSpace { conversation_id, profile_id } => |ctx, sink| ctx.allocate_browser_space_with_profile(conversation_id, profile_id, sink.as_ref()).await?;
    direct "release_browser_space", ReleaseBrowserSpace { space_id } => |ctx| ctx.release_browser_space(&space_id).await?;
    direct "pick_browser_element", PickBrowserElement { space_id } => |ctx| ctx.pick_browser_element(&space_id).await?;
    direct "execute_browser_script", ExecuteBrowserScript { req } => |ctx, sink| ctx.execute_browser_script(req, sink.as_ref()).await?;
    direct "resolve_ask", ResolveAsk { request_id, approved, note, decision } => |ctx, sink| ctx.resolve_ask_with_decision(&request_id, approved, note, decision, sink.as_ref())?;
    direct "list_pending_asks", ListPendingAsks {} => |ctx| ctx.list_pending_asks();
    direct "list_ssh_config_aliases", ListSshConfigAliases {} => |ctx| ctx.list_ssh_config_aliases()?;
    direct "list_ssh_profiles", ListSshProfiles {} => |ctx| ctx.list_ssh_profiles().await?;
    direct "save_ssh_profile", SaveSshProfile { profile } => |ctx, sink| ctx.save_ssh_profile(&profile, sink.as_ref()).await?;
    direct "delete_ssh_profile", DeleteSshProfile { profile_id } => |ctx| ctx.delete_ssh_profile(&profile_id)?;
    direct "connect_ssh_profile", ConnectSshProfile { profile_id, read_only_mode } => |ctx, sink| {
        let ro = match read_only_mode {
            Some(v) => v,
            None => true,
        };
        ctx.connect_ssh_profile(&profile_id, ro, sink.as_ref()).await?
    };
    direct "disconnect_ssh_profile", DisconnectSshProfile { profile_id } => |ctx, sink| ctx.disconnect_ssh_profile(&profile_id, sink.as_ref()).await?;
    direct "add_ssh_port_forward", AddSshPortForward { profile_id, local_port, remote_port } => |ctx, sink| ctx.add_ssh_port_forward(&profile_id, local_port, remote_port, sink.as_ref()).await?;
    direct "cancel_ssh_port_forward", CancelSshPortForward { profile_id, local_port, remote_port } => |ctx, sink| ctx.cancel_ssh_port_forward(&profile_id, local_port, remote_port, sink.as_ref()).await?;
    direct "execute_ssh_command", ExecuteSshCommand { req } => |ctx, sink| ctx.execute_ssh_command(req, sink.as_ref()).await?;
    direct "bind_conversation_ssh", BindConversationSsh { conversation_id, profile_id } => |ctx| ctx.bind_conversation_ssh(&conversation_id, profile_id.as_deref()).await?;
    direct "set_ssh_remote_dir", SetSshRemoteDir { profile_id, remote_dir } => |ctx, sink| ctx.set_ssh_remote_dir(&profile_id, remote_dir.as_deref(), sink.as_ref()).await?;
    direct "list_ssh_remote_dir", ListSshRemoteDir { profile_id, path } => |ctx| ctx.ssh.list_remote_dir(&profile_id, path.as_deref()).await?;
    direct "read_ssh_remote_file", ReadSshRemoteFile { profile_id, path } => |ctx| ctx.ssh.read_remote_file(&profile_id, &path).await?;
    direct "get_run_trace", GetRunTrace { run_id, conversation_id, limit } => |ctx| ctx.get_run_trace(run_id.as_deref(), conversation_id.as_deref(), limit)?;
    direct "report_client_log", ReportClientLog { entry } => |ctx| ctx.report_client_log(&entry)?;
    // --- Memory Palaces, Browser Profiles/Site Permissions & Capabilities ---
    direct "list_palaces", ListPalaces {} => |ctx| ctx.list_palaces()?;
    direct "save_palace", SavePalace { palace } => |ctx| ctx.save_palace(&palace)?;
    direct "delete_palace", DeletePalace { palace_id } => |ctx| ctx.delete_palace(&palace_id)?;
    direct "mount_palaces", MountPalaces { conversation_id, palace_ids } => |ctx| ctx.mount_palaces(&conversation_id, &palace_ids)?;
    direct "list_mounted_palaces", ListMountedPalaces { conversation_id } => |ctx| ctx.list_mounted_palaces(&conversation_id)?;
    direct "list_memories", ListMemories { palace_id, room, query, limit } => |ctx| ctx.list_memories(&palace_id, room.as_deref(), query.as_deref(), limit).await?;
    direct "remember_entry", RememberEntry { palace_id, room, content, conversation_id, message_id, source } => |ctx, sink| ctx.remember_entry(&palace_id, &room, &content, conversation_id, message_id, source, sink.as_ref()).await?;
    direct "delete_memory", DeleteMemory { palace_id, entry_id } => |ctx| ctx.delete_memory(&palace_id, &entry_id).await?;
    direct "export_palace", ExportPalace { palace_id } => |ctx| ctx.export_palace(&palace_id).await?;
    direct "import_palace", ImportPalace { palace_id, entries } => |ctx| ctx.import_palace(&palace_id, &entries).await?;
    direct "rebuild_palace_index", RebuildPalaceIndex { palace_id } => |ctx| ctx.rebuild_palace_index(&palace_id).await?;
    direct "list_browser_profiles", ListBrowserProfiles {} => |ctx| ctx.list_browser_profiles().await?;
    direct "cancel_browser_exec", CancelBrowserExec { space_id } => |ctx| ctx.cancel_browser_exec(&space_id).await?;
    direct "list_site_permissions", ListSitePermissions { conversation_id } => |ctx| ctx.list_site_permissions(&conversation_id)?;
    direct "revoke_site_permission", RevokeSitePermission { conversation_id, origin } => |ctx| ctx.revoke_site_permission(&conversation_id, &origin)?;
    direct "list_conversation_capabilities", ListConversationCapabilities { conversation_id } => |ctx| ctx.list_conversation_capabilities(&conversation_id)?;
    direct "revoke_conversation_capability", RevokeConversationCapability { conversation_id, capability } => |ctx| ctx.revoke_conversation_capability(&conversation_id, capability)?;
    // --- MCP Plugins, Guard Rules, Roles & Diagnose ---
    direct "list_plugins", ListPlugins {} => |ctx| ctx.list_plugins()?;
    direct "register_plugin_manifest", RegisterPluginManifest { manifest } => |ctx| ctx.register_plugin_manifest(manifest)?;
    direct "approve_plugin_start", ApprovePluginStart { plugin_id } => |ctx| ctx.approve_plugin_start(&plugin_id).await?;
    direct "enable_plugin_tools", EnablePluginTools { plugin_id } => |ctx| ctx.enable_plugin_tools(&plugin_id)?;
    direct "disable_plugin", DisablePlugin { plugin_id } => |ctx| ctx.disable_plugin(&plugin_id).await?;
    direct "delete_plugin", DeletePlugin { plugin_id } => |ctx| ctx.delete_plugin(&plugin_id).await?;
    direct "set_plugin_tool_auto_approve", SetPluginToolAutoApprove { plugin_id, tool_name, auto_approve } => |ctx| ctx.set_plugin_tool_auto_approve(&plugin_id, &tool_name, auto_approve)?;
    direct "list_guard_rules", ListGuardRules {} => |ctx| ctx.list_guard_rules()?;
    direct "save_user_guard_rule", SaveUserGuardRule { rule } => |ctx| ctx.save_user_guard_rule(rule)?;
    direct "delete_user_guard_rule", DeleteUserGuardRule { rule_id } => |ctx| ctx.delete_user_guard_rule(&rule_id)?;
    direct "save_rule_exception", SaveRuleException { exception } => |ctx| ctx.save_rule_exception(exception)?;
    direct "delete_rule_exception", DeleteRuleException { exception_id } => |ctx| ctx.delete_rule_exception(&exception_id)?;
    direct "reset_guard_rules", ResetGuardRules {} => |ctx| ctx.reset_guard_rules()?;
    direct "list_agent_roles", ListAgentRoles {} => |ctx| ctx.list_agent_roles()?;
    direct "save_custom_role", SaveCustomRole { role } => |ctx| ctx.save_custom_role(role)?;
    direct "delete_custom_role", DeleteCustomRole { role_id } => |ctx| ctx.delete_custom_role(&role_id)?;
    direct "run_diagnose", RunDiagnose {} => |ctx| ctx.run_diagnose().await?;
    // --- Feedback, Monitor, Metrics & Milestones ---
    direct "submit_feedback", SubmitFeedback { title, description, error_code, source_file, source_line, module_path, run_id, conversation_id, tags } => |ctx| ctx.submit_feedback(title, description, error_code, source_file, source_line, module_path, run_id, conversation_id, tags)?;
    direct "list_feedback", ListFeedback { status, tag, limit } => |ctx| ctx.list_feedback(status, tag.as_deref(), limit)?;
    direct "update_feedback_status", UpdateFeedbackStatus { feedback_id, status } => |ctx| ctx.update_feedback_status(&feedback_id, status)?;
    direct "get_monitor_dashboard", GetMonitorDashboard { window_hours } => |ctx| ctx.get_monitor_dashboard(window_hours)?;
    direct "get_code_metrics", GetCodeMetrics {} => |ctx| ctx.get_code_metrics()?;
    direct "list_version_milestones", ListVersionMilestones {} => |ctx| ctx.list_version_milestones()?;
    // --- Skills, Conversation Tags & Schedules ---
    direct "save_skill", SaveSkill { skill } => |ctx| ctx.save_skill(skill)?;
    direct "delete_skill", DeleteSkill { skill_id } => |ctx| ctx.delete_skill(&skill_id)?;
    direct "export_skills", ExportSkills {} => |ctx| ctx.list_skills()?;
    direct "import_skills", ImportSkills { skills } => |ctx| ctx.import_skills(skills)?;
    direct "update_conversation_tags", UpdateConversationTags { conversation_id, tags } => |ctx| ctx.update_conversation_tags(&conversation_id, &tags)?;
    direct "list_schedule_jobs", ListScheduleJobs {} => |ctx| ctx.list_schedule_jobs()?;
    direct "save_schedule_job", SaveScheduleJob { job } => |ctx| ctx.save_schedule_job(job)?;
    direct "delete_schedule_job", DeleteScheduleJob { job_id } => |ctx| ctx.delete_schedule_job(&job_id)?;
    direct "toggle_schedule_job", ToggleScheduleJob { job_id, enabled } => |ctx| ctx.toggle_schedule_job(&job_id, enabled)?;
    direct "run_schedule_job_now", RunScheduleJobNow { job_id } => |ctx| ctx.run_schedule_job_now(&job_id).await?;
    direct "list_schedule_runs", ListScheduleRuns { job_id, limit } => |ctx| ctx.list_schedule_runs(job_id.as_deref(), limit)?;
    // --- Todos & Hierarchical Work Tasks ---
    direct "list_todos", ListTodos { include_done, tag } => |ctx| {
        let inc = match include_done {
            Some(v) => v,
            None => true,
        };
        ctx.list_todos(inc, tag.as_deref())?
    };
    direct "save_todo", SaveTodo { todo } => |ctx| ctx.save_todo(todo)?;
    direct "delete_todo", DeleteTodo { todo_id } => |ctx| ctx.delete_todo(&todo_id)?;
    direct "list_work_tasks", ListWorkTasks { status, assigned_role, tag } => |ctx| ctx.list_work_tasks(status, assigned_role.as_deref(), tag.as_deref())?;
    direct "save_work_task", SaveWorkTask { task } => |ctx| ctx.save_work_task(task)?;
    direct "delete_work_task", DeleteWorkTask { task_id } => |ctx| ctx.delete_work_task(&task_id)?;
    // --- Workspace, Git, Permissions, Managed Terminal, Workflows & Background Tasks ---
    direct "browse_local_directories", BrowseLocalDirectories { path } => |ctx| ctx.browse_local_directories(path.as_deref()).await?;
    direct "pick_native_folder", PickNativeFolder {} => |ctx| ctx.pick_native_folder().await?, desktop_only;
    direct "list_workspace_entries", ListWorkspaceEntries { conversation_id, rel_dir, committed } => |ctx, sink| if committed == Some(true) { ctx.list_committed_entries(&conversation_id, rel_dir.as_deref().unwrap_or("")).await? } else { ctx.list_workspace_entries(&conversation_id, rel_dir.as_deref(), sink.as_ref()).await? };
    direct "read_workspace_file", ReadWorkspaceFile { conversation_id, rel_path, committed } => |ctx, sink| if committed == Some(true) { ctx.read_committed_file(&conversation_id, &rel_path).await? } else { ctx.read_workspace_file(&conversation_id, &rel_path, sink.as_ref()).await? };
    direct "write_workspace_file", WriteWorkspaceFile { conversation_id, rel_path, content, expected_revision } => |ctx, sink| ctx.write_workspace_file(&conversation_id, &rel_path, content, expected_revision.as_deref(), sink.as_ref()).await?;
    direct "mutate_workspace_entry", MutateWorkspaceEntry { conversation_id, op, rel_path, target_rel_path, confirm_recursive } => |ctx, sink| ctx.mutate_workspace_entry(&conversation_id, op, &rel_path, target_rel_path.as_deref(), confirm_recursive == Some(true), sink.as_ref()).await?;
    direct "init_workspace_git", InitWorkspaceGit { conversation_id } => |ctx, sink| ctx.init_workspace_git(&conversation_id, sink.as_ref()).await?;
    direct "bind_workspace", BindWorkspace { conversation_id, workspace_root } => |ctx| ctx.bind_workspace(&conversation_id, workspace_root.as_deref())?;
    direct "create_workspace", CreateWorkspace { conversation_id, name } => |ctx, sink| ctx.create_workspace(&conversation_id, name.as_deref(), sink.as_ref()).await?;
    direct "reveal_workspace", RevealWorkspace { conversation_id } => |ctx| ctx.reveal_workspace(&conversation_id).await?, desktop_only;
    direct "get_workspace_status", GetWorkspaceStatus { conversation_id } => |ctx| ctx.get_workspace_status(&conversation_id).await?;
    direct "create_git_worktree", CreateGitWorktree { conversation_id, branch_name } => |ctx| ctx.create_git_worktree(&conversation_id, &branch_name).await?;
    direct "get_git_diff", GetGitDiff { conversation_id } => |ctx| ctx.get_git_diff(&conversation_id).await?;
    direct "get_structured_diff", GetStructuredDiff { conversation_id, scope, checkpoint_id } => |ctx, sink| ctx.get_structured_diff(&conversation_id, scope.as_deref(), checkpoint_id.as_deref(), Some(sink.as_ref())).await?;
    direct "create_checkpoint", CreateCheckpoint { conversation_id, label } => |ctx| ctx.create_checkpoint(&conversation_id, &label).await?;
    direct "rollback_checkpoint", RollbackCheckpoint { conversation_id, checkpoint_id, truncate_conversation } => |ctx, sink| ctx.rollback_checkpoint_with_options(&conversation_id, &checkpoint_id, matches!(truncate_conversation, Some(true)), Some(sink.as_ref())).await?;
    direct "revert_checkpoint_file", RevertCheckpointFile { conversation_id, checkpoint_id, file_path } => |ctx, sink| ctx.revert_checkpoint_file(&conversation_id, &checkpoint_id, &file_path, Some(sink.as_ref())).await?;
    direct "set_conversation_permission", SetConversationPermission { conversation_id, mode } => |ctx| ctx.set_conversation_permission(&conversation_id, mode).await?;
    direct "execute_terminal_command", ExecuteTerminalCommand { req } => |ctx, sink| ctx.execute_terminal_command(req, sink).await?;
    direct "cancel_terminal_command", CancelTerminalCommand { exec_id } => |ctx| ctx.cancel_terminal_command(&exec_id).await?;
    direct "get_workflow_state", GetWorkflowState { conversation_id } => |ctx| ctx.get_workflow_state(&conversation_id)?;
    direct "save_workflow_plan", SaveWorkflowPlan { state } => |ctx| ctx.save_workflow_plan(state)?;
    direct "approve_workflow_plan", ApproveWorkflowPlan { conversation_id } => |ctx| ctx.approve_workflow_plan(&conversation_id).await?;
    direct "advance_workflow_stage", AdvanceWorkflowStage { conversation_id, stage } => |ctx, sink| ctx.advance_workflow_stage_async(&conversation_id, stage, sink).await?;
    direct "list_background_tasks", ListBackgroundTasks {} => |ctx| ctx.list_background_tasks()?;
    direct "cancel_background_task", CancelBackgroundTask { task_id } => |ctx| ctx.cancel_background_task(&task_id).await?;
    direct "list_workspace_hooks", ListWorkspaceHooks { conversation_id } => |ctx| ctx.list_workspace_hooks(&conversation_id)?;
    direct "approve_workspace_hooks", ApproveWorkspaceHooks { conversation_id, config_sha256 } => |ctx| ctx.approve_workspace_hooks(&conversation_id, &config_sha256)?;
    direct "generate_commit_message", GenerateCommitMessage { conversation_id, files } => |ctx| ctx.generate_commit_message(&conversation_id, &files).await?;
    direct "generate_branch_name", GenerateBranchName { conversation_id, user_message, naming_mode } => |ctx| ctx.generate_branch_name(conversation_id.as_deref(), &user_message, naming_mode.as_deref()).await?;
    direct "commit_workspace_changes", CommitWorkspaceChanges { conversation_id, subject, body, files } => |ctx, sink| ctx.commit_workspace_changes(&conversation_id, &subject, &body, &files, sink).await?;
    direct "push_workspace_branch", PushWorkspaceBranch { conversation_id, remote, branch } => |ctx, sink| ctx.push_workspace_branch(&conversation_id, remote.as_deref(), branch.as_deref(), sink).await?;
    direct "start_prompt_fanout", StartPromptFanout { conversation_id, prompt, targets } => |ctx, sink| ctx.start_prompt_fanout(&conversation_id, &prompt, &targets, sink).await?;
    direct "get_fanout_session", GetFanoutSession { session_id, conversation_id } => |ctx| ctx.get_fanout_session(session_id.as_deref(), conversation_id.as_deref())?;
    direct "merge_fanout_branch", MergeFanoutBranch { session_id, branch_id } => |ctx, sink| ctx.merge_fanout_branch(&session_id, &branch_id, sink).await?;
    direct "discard_fanout", DiscardFanout { session_id } => |ctx, sink| ctx.discard_fanout(&session_id, sink).await?;
    // --- Card 6.4 (R6): Backend-Persisted Message Queue & Immediate Interrupt (`inject`) ---
    direct "list_queued_messages", ListQueuedMessages { conversation_id } => |ctx| ctx.list_queued_messages(&conversation_id)?;
    direct "enqueue_message", EnqueueMessage { conversation_id, content, attachments } => |ctx, sink| ctx.enqueue_message(&conversation_id, &content, &attachments, sink)?;
    direct "update_queued_message", UpdateQueuedMessage { message_id, content } => |ctx, sink| ctx.update_queued_message(&message_id, &content, sink)?;
    direct "delete_queued_message", DeleteQueuedMessage { message_id } => |ctx, sink| ctx.delete_queued_message(&message_id, sink)?;
    direct "resume_message_queue", ResumeMessageQueue { conversation_id } => |ctx, sink| ctx.resume_message_queue(&conversation_id, sink)?;
    direct "inject_run_message", InjectRunMessage { conversation_id, run_id, content, queued_message_id } => |ctx, sink| ctx.inject_run_message(&conversation_id, run_id.as_deref(), content, queued_message_id.as_deref(), sink)?;
}

static COMMAND_INDEX: OnceLock<HashMap<&'static str, &'static CommandEntry>> = OnceLock::new();

/// Validates that a command table slice has non-empty, strictly unique command names.
pub fn validate_command_table(entries: &[CommandEntry]) -> AppResult<()> {
    let mut seen: HashSet<&str> = HashSet::with_capacity(entries.len());
    for entry in entries {
        if entry.name.trim().is_empty() {
            return Err(AppError::bug(
                "APP-010",
                "Command dispatch table invariant violated: empty command name entry",
                file!(),
                line!(),
            ));
        }
        if !seen.insert(entry.name) {
            return Err(AppError::bug(
                "APP-010",
                format!(
                    "Command dispatch table invariant violated: duplicate command name '{}'",
                    entry.name
                ),
                file!(),
                line!(),
            ));
        }
    }
    Ok(())
}

/// Startup assertion verifying `COMMAND_TABLE` contains zero duplicate command names (Card 2.3 / M12 #4).
pub fn assert_command_table_unique() -> AppResult<()> {
    let validation = validate_command_table(COMMAND_TABLE);
    debug_assert!(
        validation.is_ok(),
        "APP-010: command table duplicate-name invariant violated: {:?}",
        validation.as_ref().err()
    );
    validation?;
    COMMAND_INDEX.get_or_init(|| {
        let mut map = HashMap::with_capacity(COMMAND_TABLE.len());
        for entry in COMMAND_TABLE {
            map.insert(entry.name, entry);
        }
        map
    });
    Ok(())
}

fn command_index() -> AppResult<&'static HashMap<&'static str, &'static CommandEntry>> {
    if let Some(map) = COMMAND_INDEX.get() {
        return Ok(map);
    }
    assert_command_table_unique()?;
    COMMAND_INDEX.get().ok_or_else(|| {
        AppError::bug(
            "APP-010",
            "Command dispatch index failed to initialize",
            file!(),
            line!(),
        )
    })
}

fn lookup_command(name: &str, source: CommandSource) -> AppResult<Option<CommandHandler>> {
    Ok(command_index()?.get(name)
        .filter(|entry| matches!(source, CommandSource::Native) || entry.available_over_http)
        .map(|entry| entry.handler))
}

pub async fn dispatch_command(
    ctx: &AppContext,
    cmd: Command,
    sink: Arc<dyn EventSink>,
) -> AppResult<Value> {
    let name = command_name(&cmd);
    let handler = lookup_command(name, CommandSource::Native)?.ok_or_else(|| {
        AppError::NotFound(format!("Unknown command: {name}"))
    })?;
    handler(ctx, cmd, sink).await
}

pub async fn dispatch_raw_command(
    ctx: &AppContext,
    payload: Value,
    sink: Arc<dyn EventSink>,
) -> AppResult<Value> {
    let cmd_name = payload
        .get("cmd")
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::InvalidInput("Missing string field 'cmd'".to_string()))?;
    let handler = lookup_command(cmd_name, CommandSource::Http)?
        .ok_or_else(|| AppError::NotFound(format!("Unknown command: {cmd_name}")))?;
    let cmd_name_owned = cmd_name.to_string();
    let parsed: Command = serde_json::from_value(payload).map_err(|err| {
        AppError::InvalidInput(format!(
            "Invalid arguments for command '{cmd_name_owned}': {err}"
        ))
    })?;
    handler(ctx, parsed, sink).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn dummy_handler(_ctx: &AppContext, _cmd: Command, _sink: Arc<dyn EventSink>) -> CommandFuture<'_> {
        Box::pin(async { Ok(Value::Null) })
    }

    #[test]
    fn command_table_has_zero_duplicates_and_non_empty_names() {
        assert_command_table_unique().expect("COMMAND_TABLE must have unique names");
        let index = command_index().expect("command index initialized");
        assert_eq!(index.len(), COMMAND_TABLE.len());
    }

    /// Every declared name must be the serde wire tag of the variant it is declared with,
    /// otherwise raw HTTP dispatch would route a name to a handler for another variant.
    #[test]
    fn every_declared_name_is_the_serde_wire_tag_of_its_variant() {
        for entry in COMMAND_TABLE {
            match serde_json::from_value::<Command>(json!({ "cmd": entry.name })) {
                Ok(cmd) => assert_eq!(command_name(&cmd), entry.name),
                Err(err) => {
                    let message = err.to_string();
                    assert!(
                        !message.contains("unknown variant"),
                        "'{}' is not a Command wire name: {message}",
                        entry.name
                    );
                }
            }
        }
    }

    #[test]
    fn duplicate_command_name_fails_validation_with_app_010() {
        let dup_table = [
            CommandEntry { name: "get_config", handler: dummy_handler, available_over_http: true },
            CommandEntry { name: "get_config", handler: dummy_handler, available_over_http: true },
        ];
        let err = validate_command_table(&dup_table).expect_err("duplicate must fail");
        assert_eq!(err.code(), "APP-010");
        assert!(err.to_string().contains("duplicate command name 'get_config'"));
    }

    #[test]
    fn unknown_command_name_returns_not_found() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        rt.block_on(async {
            let ctx = AppContext::open_in_memory().expect("in-memory app context");
            let sink = ctx.broadcast_sink();
            let err =
                dispatch_raw_command(&ctx, json!({ "cmd": "nonexistent_command_xyz" }), sink)
                    .await
                    .expect_err("unknown command must return NotFound");
            assert!(
                matches!(err, AppError::NotFound(_)),
                "expected AppError::NotFound, got {err:?}"
            );
        });
    }
}

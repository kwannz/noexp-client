//! Unified static command dispatch table shared by both `desktop` and `server` shells (M12 #4).
//!
//! Every command is registered in exactly ONE place (`COMMAND_TABLE`), validated for zero
//! duplicate command names at startup (`assert_command_table_unique`), and dispatched through
//! `dispatch_command` / `dispatch_json_command`.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};

use serde_json::Value;

use kernel::{AppError, AppResult, Command, EventSink};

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

fn command_name(cmd: &Command) -> &'static str {
    match cmd {
        Command::GetComputerStatus => "get_computer_status",
        Command::ListComputerWindows { .. } => "list_computer_windows",
        Command::SnapshotComputer { .. } => "snapshot_computer",
        Command::CaptureComputerScreenshot { .. } => "capture_computer_screenshot",
        Command::ExecuteComputerAction { .. } => "execute_computer_action",
        Command::GetConfig => "get_config",
        Command::SaveConfig { .. } => "save_config",
        Command::ListModels => "list_models",
        Command::SyncGatewayModels => "sync_gateway_models",
        Command::TestGatewayConnection { .. } => "test_gateway_connection",
        Command::ListSkills => "list_skills",
        Command::ListConversations { .. } => "list_conversations",
        Command::CreateConversation { .. } => "create_conversation",
        Command::RenameConversation { .. } => "rename_conversation",
        Command::UpdateConversationModel { .. } => "update_conversation_model",
        Command::UpdateConversationSkill { .. } => "update_conversation_skill",
        Command::CompactConversation { .. } => "compact_conversation",
        Command::DeleteConversation { .. } => "delete_conversation",
        Command::GetConversationTree { .. } => "get_conversation_tree",
        Command::SwitchBranch { .. } => "switch_branch",
        Command::ForkConversation { .. } => "fork_conversation",
        Command::SetMessageMuted { .. } => "set_message_muted",
        Command::GetTokenBudget { .. } => "get_token_budget",
        Command::ListCompactionSegments { .. } => "list_compaction_segments",
        Command::RestoreCompactedSegment { .. } => "restore_compacted_segment",
        Command::FetchStoredOutput { .. } => "fetch_stored_output",
        Command::EnhancePrompt { .. } => "enhance_prompt",
        Command::SendMessage { .. } => "send_message",
        Command::RetryMessageWithModel { .. } => "retry_message_with_model",
        Command::CancelRun { .. } => "cancel_run",
        Command::ListGroupBots { .. } => "list_group_bots",
        Command::SaveGroupBots { .. } => "save_group_bots",
        Command::SendGroupMessage { .. } => "send_group_message",
        Command::CancelGroupRound { .. } => "cancel_group_round",
        Command::ListBrowserSpaces => "list_browser_spaces",
        Command::AllocateBrowserSpace { .. } => "allocate_browser_space",
        Command::ReleaseBrowserSpace { .. } => "release_browser_space",
        Command::PickBrowserElement { .. } => "pick_browser_element",
        Command::ExecuteBrowserScript { .. } => "execute_browser_script",
        Command::ResolveAsk { .. } => "resolve_ask",
        Command::ListPendingAsks => "list_pending_asks",
        Command::ListSshConfigAliases => "list_ssh_config_aliases",
        Command::ListSshProfiles => "list_ssh_profiles",
        Command::SaveSshProfile { .. } => "save_ssh_profile",
        Command::DeleteSshProfile { .. } => "delete_ssh_profile",
        Command::ConnectSshProfile { .. } => "connect_ssh_profile",
        Command::DisconnectSshProfile { .. } => "disconnect_ssh_profile",
        Command::AddSshPortForward { .. } => "add_ssh_port_forward",
        Command::CancelSshPortForward { .. } => "cancel_ssh_port_forward",
        Command::ExecuteSshCommand { .. } => "execute_ssh_command",
        Command::GetRunTrace { .. } => "get_run_trace",
        Command::ReportClientLog { .. } => "report_client_log",
        Command::ListPalaces => "list_palaces",
        Command::SavePalace { .. } => "save_palace",
        Command::DeletePalace { .. } => "delete_palace",
        Command::MountPalaces { .. } => "mount_palaces",
        Command::ListMountedPalaces { .. } => "list_mounted_palaces",
        Command::ListMemories { .. } => "list_memories",
        Command::RememberEntry { .. } => "remember_entry",
        Command::DeleteMemory { .. } => "delete_memory",
        Command::ExportPalace { .. } => "export_palace",
        Command::ImportPalace { .. } => "import_palace",
        Command::RebuildPalaceIndex { .. } => "rebuild_palace_index",
        Command::ListBrowserProfiles => "list_browser_profiles",
        Command::CancelBrowserExec { .. } => "cancel_browser_exec",
        Command::ListSitePermissions { .. } => "list_site_permissions",
        Command::RevokeSitePermission { .. } => "revoke_site_permission",
        Command::ListConversationCapabilities { .. } => "list_conversation_capabilities",
        Command::RevokeConversationCapability { .. } => "revoke_conversation_capability",
        Command::ListPlugins => "list_plugins",
        Command::RegisterPluginManifest { .. } => "register_plugin_manifest",
        Command::ApprovePluginStart { .. } => "approve_plugin_start",
        Command::EnablePluginTools { .. } => "enable_plugin_tools",
        Command::DisablePlugin { .. } => "disable_plugin",
        Command::DeletePlugin { .. } => "delete_plugin",
        Command::SetPluginToolAutoApprove { .. } => "set_plugin_tool_auto_approve",
        Command::ListGuardRules => "list_guard_rules",
        Command::SaveUserGuardRule { .. } => "save_user_guard_rule",
        Command::DeleteUserGuardRule { .. } => "delete_user_guard_rule",
        Command::SaveRuleException { .. } => "save_rule_exception",
        Command::DeleteRuleException { .. } => "delete_rule_exception",
        Command::ResetGuardRules => "reset_guard_rules",
        Command::ListAgentRoles => "list_agent_roles",
        Command::SaveCustomRole { .. } => "save_custom_role",
        Command::DeleteCustomRole { .. } => "delete_custom_role",
        Command::RunDiagnose => "run_diagnose",
        Command::SubmitFeedback { .. } => "submit_feedback",
        Command::ListFeedback { .. } => "list_feedback",
        Command::UpdateFeedbackStatus { .. } => "update_feedback_status",
        Command::GetMonitorDashboard { .. } => "get_monitor_dashboard",
        Command::GetCodeMetrics => "get_code_metrics",
        Command::ListVersionMilestones => "list_version_milestones",
        Command::SaveSkill { .. } => "save_skill",
        Command::DeleteSkill { .. } => "delete_skill",
        Command::ExportSkills => "export_skills",
        Command::ImportSkills { .. } => "import_skills",
        Command::UpdateConversationTags { .. } => "update_conversation_tags",
        Command::ListScheduleJobs => "list_schedule_jobs",
        Command::SaveScheduleJob { .. } => "save_schedule_job",
        Command::DeleteScheduleJob { .. } => "delete_schedule_job",
        Command::ToggleScheduleJob { .. } => "toggle_schedule_job",
        Command::RunScheduleJobNow { .. } => "run_schedule_job_now",
        Command::ListScheduleRuns { .. } => "list_schedule_runs",
        Command::ListTodos { .. } => "list_todos",
        Command::SaveTodo { .. } => "save_todo",
        Command::DeleteTodo { .. } => "delete_todo",
        Command::ListWorkTasks { .. } => "list_work_tasks",
        Command::SaveWorkTask { .. } => "save_work_task",
        Command::DeleteWorkTask { .. } => "delete_work_task",
        Command::BrowseLocalDirectories { .. } => "browse_local_directories",
        Command::PickNativeFolder => "pick_native_folder",
        Command::ListWorkspaceEntries { .. } => "list_workspace_entries",
        Command::ReadWorkspaceFile { .. } => "read_workspace_file",
        Command::WriteWorkspaceFile { .. } => "write_workspace_file",
        Command::MutateWorkspaceEntry { .. } => "mutate_workspace_entry",
        Command::InitWorkspaceGit { .. } => "init_workspace_git",
        Command::BindWorkspace { .. } => "bind_workspace",
        Command::CreateWorkspace { .. } => "create_workspace",
        Command::RevealWorkspace { .. } => "reveal_workspace",
        Command::GetWorkspaceStatus { .. } => "get_workspace_status",
        Command::CreateGitWorktree { .. } => "create_git_worktree",
        Command::GetGitDiff { .. } => "get_git_diff",
        Command::GetStructuredDiff { .. } => "get_structured_diff",
        Command::CreateCheckpoint { .. } => "create_checkpoint",
        Command::RollbackCheckpoint { .. } => "rollback_checkpoint",
        Command::RevertCheckpointFile { .. } => "revert_checkpoint_file",
        Command::SetConversationPermission { .. } => "set_conversation_permission",
        Command::ExecuteTerminalCommand { .. } => "execute_terminal_command",
        Command::CancelTerminalCommand { .. } => "cancel_terminal_command",
        Command::GetWorkflowState { .. } => "get_workflow_state",
        Command::SaveWorkflowPlan { .. } => "save_workflow_plan",
        Command::ApproveWorkflowPlan { .. } => "approve_workflow_plan",
        Command::AdvanceWorkflowStage { .. } => "advance_workflow_stage",
        Command::ListBackgroundTasks => "list_background_tasks",
        Command::CancelBackgroundTask { .. } => "cancel_background_task",
        Command::ListWorkspaceHooks { .. } => "list_workspace_hooks",
        Command::ApproveWorkspaceHooks { .. } => "approve_workspace_hooks",
        Command::GenerateCommitMessage { .. } => "generate_commit_message",
        Command::GenerateBranchName { .. } => "generate_branch_name",
        Command::CommitWorkspaceChanges { .. } => "commit_workspace_changes",
        Command::PushWorkspaceBranch { .. } => "push_workspace_branch",
        Command::StartPromptFanout { .. } => "start_prompt_fanout",
        Command::GetFanoutSession { .. } => "get_fanout_session",
        Command::MergeFanoutBranch { .. } => "merge_fanout_branch",
        Command::DiscardFanout { .. } => "discard_fanout",
        Command::ListQueuedMessages { .. } => "list_queued_messages",
        Command::EnqueueMessage { .. } => "enqueue_message",
        Command::UpdateQueuedMessage { .. } => "update_queued_message",
        Command::DeleteQueuedMessage { .. } => "delete_queued_message",
        Command::ResumeMessageQueue { .. } => "resume_message_queue",
        Command::InjectRunMessage { .. } => "inject_run_message",
    }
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

macro_rules! sync_cmd {
    ($name:literal, $pat:pat => |$ctx:ident| $body:expr) => {
        CommandEntry {
            name: $name,
            available_over_http: true,
            handler: |$ctx, cmd, _sink| {
                Box::pin(async move {
                    match cmd {
                        $pat => Ok(serde_json::to_value($body)?),
                        other => Err(command_variant_mismatch($name, command_name(&other))),
                    }
                })
            },
        }
    };
    ($name:literal, $pat:pat => |$ctx:ident, $sink:ident| $body:expr) => {
        CommandEntry {
            name: $name,
            available_over_http: true,
            handler: |$ctx, cmd, $sink| {
                Box::pin(async move {
                    match cmd {
                        $pat => Ok(serde_json::to_value($body)?),
                        other => Err(command_variant_mismatch($name, command_name(&other))),
                    }
                })
            },
        }
    };
}

macro_rules! async_cmd {
    ($name:literal, $pat:pat => |$ctx:ident| $body:expr) => {
        CommandEntry {
            name: $name,
            available_over_http: true,
            handler: |$ctx, cmd, _sink| {
                Box::pin(async move {
                    match cmd {
                        $pat => Ok(serde_json::to_value($body)?),
                        other => Err(command_variant_mismatch($name, command_name(&other))),
                    }
                })
            },
        }
    };
    ($name:literal, $pat:pat => |$ctx:ident, $sink:ident| $body:expr) => {
        CommandEntry {
            name: $name,
            available_over_http: true,
            handler: |$ctx, cmd, $sink| {
                Box::pin(async move {
                    match cmd {
                        $pat => Ok(serde_json::to_value($body)?),
                        other => Err(command_variant_mismatch($name, command_name(&other))),
                    }
                })
            },
        }
    };
}

macro_rules! blocking_cmd {
    ($name:literal, $pat:pat => |$ctx:ident| $body:expr) => {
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

/// Single authoritative static registry of all commands supported by noexp (`desktop` + `server`).
pub static COMMAND_TABLE: &[CommandEntry] = &[
    async_cmd!("get_computer_status", Command::GetComputerStatus => |ctx| ctx.get_computer_status().await?).desktop_only(),
    async_cmd!("list_computer_windows", Command::ListComputerWindows { app } => |ctx| ctx.list_computer_windows(app.as_deref()).await?).desktop_only(),
    async_cmd!("snapshot_computer", Command::SnapshotComputer { req } => |ctx| ctx.snapshot_computer(req).await?).desktop_only(),
    async_cmd!("capture_computer_screenshot", Command::CaptureComputerScreenshot { req } => |ctx| ctx.capture_computer_screenshot(req).await?).desktop_only(),
    async_cmd!("execute_computer_action", Command::ExecuteComputerAction { conversation_id, req } => |ctx, sink| ctx.execute_computer_action(conversation_id.as_deref(), req, sink).await?).desktop_only(),
    // --- Core Config, Models, Conversations & Runs ---
    sync_cmd!("get_config", Command::GetConfig => |ctx| ctx.get_config()?),
    sync_cmd!("save_config", Command::SaveConfig { config } => |ctx| ctx.save_config(&config)?),
    async_cmd!("list_models", Command::ListModels => |ctx| ctx.list_models().await?),
    async_cmd!("sync_gateway_models", Command::SyncGatewayModels => |ctx| ctx.sync_gateway_models().await?),
    async_cmd!("test_gateway_connection", Command::TestGatewayConnection { config } => |ctx| ctx.test_gateway_connection(&config).await?),
    sync_cmd!("list_skills", Command::ListSkills => |ctx| ctx.list_skills()?),
    blocking_cmd!("list_conversations", Command::ListConversations { query } => |ctx| ctx.list_conversations(query.as_deref())?),
    sync_cmd!("create_conversation", Command::CreateConversation { title, active_model, skill_id } => |ctx| ctx.create_conversation(title, active_model, skill_id)?),
    sync_cmd!("rename_conversation", Command::RenameConversation { conversation_id, title } => |ctx| ctx.rename_conversation(&conversation_id, &title)?),
    sync_cmd!("update_conversation_model", Command::UpdateConversationModel { conversation_id, model } => |ctx| ctx.update_conversation_model(&conversation_id, &model)?),
    sync_cmd!("update_conversation_skill", Command::UpdateConversationSkill { conversation_id, skill_id } => |ctx| ctx.update_conversation_skill(&conversation_id, skill_id.as_deref())?),
    async_cmd!("compact_conversation", Command::CompactConversation { conversation_id } => |ctx| ctx.compact_conversation(&conversation_id).await?),
    async_cmd!("delete_conversation", Command::DeleteConversation { conversation_id } => |ctx| ctx.delete_conversation(&conversation_id).await?),
    blocking_cmd!("get_conversation_tree", Command::GetConversationTree { conversation_id } => |ctx| ctx.get_conversation_tree(&conversation_id)?),
    blocking_cmd!("switch_branch", Command::SwitchBranch { conversation_id, parent_id, child_id } => |ctx| ctx.switch_branch(&conversation_id, &parent_id, &child_id)?),
    blocking_cmd!("fork_conversation", Command::ForkConversation { conversation_id, from_message_id } => |ctx| ctx.fork_conversation(&conversation_id, from_message_id.as_deref())?),
    sync_cmd!("set_message_muted", Command::SetMessageMuted { conversation_id, message_id, muted } => |ctx| ctx.set_message_muted(&conversation_id, &message_id, muted)?),
    blocking_cmd!("get_token_budget", Command::GetTokenBudget { conversation_id } => |ctx| ctx.get_token_budget(&conversation_id)?),
    sync_cmd!("list_compaction_segments", Command::ListCompactionSegments { conversation_id } => |ctx| ctx.list_compaction_segments(&conversation_id)?),
    sync_cmd!("restore_compacted_segment", Command::RestoreCompactedSegment { conversation_id, segment_id } => |ctx| ctx.restore_compacted_segment(&conversation_id, &segment_id)?),
    sync_cmd!("fetch_stored_output", Command::FetchStoredOutput { ref_id, conversation_id } => |ctx| ctx.fetch_stored_output(&ref_id, conversation_id.as_deref())?),
    async_cmd!("enhance_prompt", Command::EnhancePrompt { raw_prompt, skill_id, model_id } => |ctx| ctx.enhance_prompt(&raw_prompt, skill_id.as_deref(), model_id.as_deref()).await?),
    sync_cmd!("send_message", Command::SendMessage { req } => |ctx, sink| ctx.send_message(req, Arc::clone(&sink))?),
    sync_cmd!("retry_message_with_model", Command::RetryMessageWithModel { req } => |ctx, sink| ctx.retry_message_with_model(req, Arc::clone(&sink))?),
    sync_cmd!("cancel_run", Command::CancelRun { run_id } => |ctx| ctx.cancel_run(&run_id)),
    blocking_cmd!("list_group_bots", Command::ListGroupBots { conversation_id } => |ctx| ctx.list_group_bots(&conversation_id)?),
    async_cmd!("save_group_bots", Command::SaveGroupBots { conversation_id, bots } => |ctx| ctx.save_group_bots(&conversation_id, bots).await?),
    sync_cmd!("send_group_message", Command::SendGroupMessage { req } => |ctx, sink| ctx.send_group_message(req, Arc::clone(&sink))?),
    sync_cmd!("cancel_group_round", Command::CancelGroupRound { round_id } => |ctx| ctx.cancel_group_round(&round_id)),
    // --- Browser, Approvals, SSH & Diagnostics ---
    async_cmd!("list_browser_spaces", Command::ListBrowserSpaces => |ctx| ctx.list_browser_spaces().await?),
    async_cmd!("allocate_browser_space", Command::AllocateBrowserSpace { conversation_id, profile_id } => |ctx, sink| ctx.allocate_browser_space_with_profile(conversation_id, profile_id, sink.as_ref()).await?),
    async_cmd!("release_browser_space", Command::ReleaseBrowserSpace { space_id } => |ctx| ctx.release_browser_space(&space_id).await?),
    async_cmd!("pick_browser_element", Command::PickBrowserElement { space_id } => |ctx| ctx.pick_browser_element(&space_id).await?),
    async_cmd!("execute_browser_script", Command::ExecuteBrowserScript { req } => |ctx, sink| ctx.execute_browser_script(req, sink.as_ref()).await?),
    sync_cmd!("resolve_ask", Command::ResolveAsk { request_id, approved, note, decision } => |ctx, sink| ctx.resolve_ask_with_decision(&request_id, approved, note, decision, sink.as_ref())?),
    sync_cmd!("list_pending_asks", Command::ListPendingAsks => |ctx| ctx.list_pending_asks()),
    sync_cmd!("list_ssh_config_aliases", Command::ListSshConfigAliases => |ctx| ctx.list_ssh_config_aliases()?),
    async_cmd!("list_ssh_profiles", Command::ListSshProfiles => |ctx| ctx.list_ssh_profiles().await?),
    async_cmd!("save_ssh_profile", Command::SaveSshProfile { profile } => |ctx, sink| ctx.save_ssh_profile(&profile, sink.as_ref()).await?),
    sync_cmd!("delete_ssh_profile", Command::DeleteSshProfile { profile_id } => |ctx| ctx.delete_ssh_profile(&profile_id)?),
    async_cmd!("connect_ssh_profile", Command::ConnectSshProfile { profile_id, read_only_mode } => |ctx, sink| {
        let ro = match read_only_mode {
            Some(v) => v,
            None => true,
        };
        ctx.connect_ssh_profile(&profile_id, ro, sink.as_ref()).await?
    }),
    async_cmd!("disconnect_ssh_profile", Command::DisconnectSshProfile { profile_id } => |ctx, sink| ctx.disconnect_ssh_profile(&profile_id, sink.as_ref()).await?),
    async_cmd!("add_ssh_port_forward", Command::AddSshPortForward { profile_id, local_port, remote_port } => |ctx, sink| ctx.add_ssh_port_forward(&profile_id, local_port, remote_port, sink.as_ref()).await?),
    async_cmd!("cancel_ssh_port_forward", Command::CancelSshPortForward { profile_id, local_port, remote_port } => |ctx, sink| ctx.cancel_ssh_port_forward(&profile_id, local_port, remote_port, sink.as_ref()).await?),
    async_cmd!("execute_ssh_command", Command::ExecuteSshCommand { req } => |ctx, sink| ctx.execute_ssh_command(req, sink.as_ref()).await?),
    sync_cmd!("get_run_trace", Command::GetRunTrace { run_id, conversation_id, limit } => |ctx| ctx.get_run_trace(run_id.as_deref(), conversation_id.as_deref(), limit)?),
    sync_cmd!("report_client_log", Command::ReportClientLog { entry } => |ctx| ctx.report_client_log(&entry)?),
    // --- Memory Palaces, Browser Profiles/Site Permissions & Capabilities ---
    sync_cmd!("list_palaces", Command::ListPalaces => |ctx| ctx.list_palaces()?),
    sync_cmd!("save_palace", Command::SavePalace { palace } => |ctx| ctx.save_palace(&palace)?),
    sync_cmd!("delete_palace", Command::DeletePalace { palace_id } => |ctx| ctx.delete_palace(&palace_id)?),
    sync_cmd!("mount_palaces", Command::MountPalaces { conversation_id, palace_ids } => |ctx| ctx.mount_palaces(&conversation_id, &palace_ids)?),
    sync_cmd!("list_mounted_palaces", Command::ListMountedPalaces { conversation_id } => |ctx| ctx.list_mounted_palaces(&conversation_id)?),
    async_cmd!("list_memories", Command::ListMemories { palace_id, room, query, limit } => |ctx| ctx.list_memories(&palace_id, room.as_deref(), query.as_deref(), limit).await?),
    async_cmd!("remember_entry", Command::RememberEntry { palace_id, room, content, conversation_id, message_id, source } => |ctx, sink| ctx.remember_entry(&palace_id, &room, &content, conversation_id, message_id, source, sink.as_ref()).await?),
    async_cmd!("delete_memory", Command::DeleteMemory { palace_id, entry_id } => |ctx| ctx.delete_memory(&palace_id, &entry_id).await?),
    async_cmd!("export_palace", Command::ExportPalace { palace_id } => |ctx| ctx.export_palace(&palace_id).await?),
    async_cmd!("import_palace", Command::ImportPalace { palace_id, entries } => |ctx| ctx.import_palace(&palace_id, &entries).await?),
    async_cmd!("rebuild_palace_index", Command::RebuildPalaceIndex { palace_id } => |ctx| ctx.rebuild_palace_index(&palace_id).await?),
    async_cmd!("list_browser_profiles", Command::ListBrowserProfiles => |ctx| ctx.list_browser_profiles().await?),
    async_cmd!("cancel_browser_exec", Command::CancelBrowserExec { space_id } => |ctx| ctx.cancel_browser_exec(&space_id).await?),
    sync_cmd!("list_site_permissions", Command::ListSitePermissions { conversation_id } => |ctx| ctx.list_site_permissions(&conversation_id)?),
    sync_cmd!("revoke_site_permission", Command::RevokeSitePermission { conversation_id, origin } => |ctx| ctx.revoke_site_permission(&conversation_id, &origin)?),
    sync_cmd!("list_conversation_capabilities", Command::ListConversationCapabilities { conversation_id } => |ctx| ctx.list_conversation_capabilities(&conversation_id)?),
    sync_cmd!("revoke_conversation_capability", Command::RevokeConversationCapability { conversation_id, capability } => |ctx| ctx.revoke_conversation_capability(&conversation_id, capability)?),
    // --- MCP Plugins, Guard Rules, Roles & Diagnose ---
    sync_cmd!("list_plugins", Command::ListPlugins => |ctx| ctx.list_plugins()?),
    sync_cmd!("register_plugin_manifest", Command::RegisterPluginManifest { manifest } => |ctx| ctx.register_plugin_manifest(manifest)?),
    async_cmd!("approve_plugin_start", Command::ApprovePluginStart { plugin_id } => |ctx| ctx.approve_plugin_start(&plugin_id).await?),
    sync_cmd!("enable_plugin_tools", Command::EnablePluginTools { plugin_id } => |ctx| ctx.enable_plugin_tools(&plugin_id)?),
    async_cmd!("disable_plugin", Command::DisablePlugin { plugin_id } => |ctx| ctx.disable_plugin(&plugin_id).await?),
    async_cmd!("delete_plugin", Command::DeletePlugin { plugin_id } => |ctx| ctx.delete_plugin(&plugin_id).await?),
    sync_cmd!("set_plugin_tool_auto_approve", Command::SetPluginToolAutoApprove { plugin_id, tool_name, auto_approve } => |ctx| ctx.set_plugin_tool_auto_approve(&plugin_id, &tool_name, auto_approve)?),
    sync_cmd!("list_guard_rules", Command::ListGuardRules => |ctx| ctx.list_guard_rules()?),
    sync_cmd!("save_user_guard_rule", Command::SaveUserGuardRule { rule } => |ctx| ctx.save_user_guard_rule(rule)?),
    sync_cmd!("delete_user_guard_rule", Command::DeleteUserGuardRule { rule_id } => |ctx| ctx.delete_user_guard_rule(&rule_id)?),
    sync_cmd!("save_rule_exception", Command::SaveRuleException { exception } => |ctx| ctx.save_rule_exception(exception)?),
    sync_cmd!("delete_rule_exception", Command::DeleteRuleException { exception_id } => |ctx| ctx.delete_rule_exception(&exception_id)?),
    sync_cmd!("reset_guard_rules", Command::ResetGuardRules => |ctx| ctx.reset_guard_rules()?),
    sync_cmd!("list_agent_roles", Command::ListAgentRoles => |ctx| ctx.list_agent_roles()?),
    sync_cmd!("save_custom_role", Command::SaveCustomRole { role } => |ctx| ctx.save_custom_role(role)?),
    sync_cmd!("delete_custom_role", Command::DeleteCustomRole { role_id } => |ctx| ctx.delete_custom_role(&role_id)?),
    async_cmd!("run_diagnose", Command::RunDiagnose => |ctx| ctx.run_diagnose().await?),
    // --- Feedback, Monitor, Metrics & Milestones ---
    sync_cmd!("submit_feedback", Command::SubmitFeedback { title, description, error_code, source_file, source_line, module_path, run_id, conversation_id, tags } => |ctx| ctx.submit_feedback(title, description, error_code, source_file, source_line, module_path, run_id, conversation_id, tags)?),
    sync_cmd!("list_feedback", Command::ListFeedback { status, tag, limit } => |ctx| ctx.list_feedback(status, tag.as_deref(), limit)?),
    sync_cmd!("update_feedback_status", Command::UpdateFeedbackStatus { feedback_id, status } => |ctx| ctx.update_feedback_status(&feedback_id, status)?),
    sync_cmd!("get_monitor_dashboard", Command::GetMonitorDashboard { window_hours } => |ctx| ctx.get_monitor_dashboard(window_hours)?),
    sync_cmd!("get_code_metrics", Command::GetCodeMetrics => |ctx| ctx.get_code_metrics()?),
    sync_cmd!("list_version_milestones", Command::ListVersionMilestones => |ctx| ctx.list_version_milestones()?),
    // --- Skills, Conversation Tags & Schedules ---
    sync_cmd!("save_skill", Command::SaveSkill { skill } => |ctx| ctx.save_skill(skill)?),
    sync_cmd!("delete_skill", Command::DeleteSkill { skill_id } => |ctx| ctx.delete_skill(&skill_id)?),
    sync_cmd!("export_skills", Command::ExportSkills => |ctx| ctx.export_skills()?),
    sync_cmd!("import_skills", Command::ImportSkills { skills } => |ctx| ctx.import_skills(skills)?),
    sync_cmd!("update_conversation_tags", Command::UpdateConversationTags { conversation_id, tags } => |ctx| ctx.update_conversation_tags(&conversation_id, &tags)?),
    sync_cmd!("list_schedule_jobs", Command::ListScheduleJobs => |ctx| ctx.list_schedule_jobs()?),
    sync_cmd!("save_schedule_job", Command::SaveScheduleJob { job } => |ctx| ctx.save_schedule_job(job)?),
    sync_cmd!("delete_schedule_job", Command::DeleteScheduleJob { job_id } => |ctx| ctx.delete_schedule_job(&job_id)?),
    sync_cmd!("toggle_schedule_job", Command::ToggleScheduleJob { job_id, enabled } => |ctx| ctx.toggle_schedule_job(&job_id, enabled)?),
    async_cmd!("run_schedule_job_now", Command::RunScheduleJobNow { job_id } => |ctx| ctx.run_schedule_job_now(&job_id).await?),
    sync_cmd!("list_schedule_runs", Command::ListScheduleRuns { job_id, limit } => |ctx| ctx.list_schedule_runs(job_id.as_deref(), limit)?),
    // --- Todos & Hierarchical Work Tasks ---
    sync_cmd!("list_todos", Command::ListTodos { include_done, tag } => |ctx| {
        let inc = match include_done {
            Some(v) => v,
            None => true,
        };
        ctx.list_todos(inc, tag.as_deref())?
    }),
    sync_cmd!("save_todo", Command::SaveTodo { todo } => |ctx| ctx.save_todo(todo)?),
    sync_cmd!("delete_todo", Command::DeleteTodo { todo_id } => |ctx| ctx.delete_todo(&todo_id)?),
    sync_cmd!("list_work_tasks", Command::ListWorkTasks { status, assigned_role, tag } => |ctx| ctx.list_work_tasks(status, assigned_role.as_deref(), tag.as_deref())?),
    sync_cmd!("save_work_task", Command::SaveWorkTask { task } => |ctx| ctx.save_work_task(task)?),
    sync_cmd!("delete_work_task", Command::DeleteWorkTask { task_id } => |ctx| ctx.delete_work_task(&task_id)?),
    // --- Workspace, Git, Permissions, Managed Terminal, Workflows & Background Tasks ---
    async_cmd!("browse_local_directories", Command::BrowseLocalDirectories { path } => |ctx| ctx.browse_local_directories(path.as_deref()).await?),
    async_cmd!("pick_native_folder", Command::PickNativeFolder => |ctx| ctx.pick_native_folder().await?).desktop_only(),
    async_cmd!("list_workspace_entries", Command::ListWorkspaceEntries { conversation_id, rel_dir } => |ctx, sink| ctx.list_workspace_entries(&conversation_id, rel_dir.as_deref(), sink.as_ref()).await?),
    async_cmd!("read_workspace_file", Command::ReadWorkspaceFile { conversation_id, rel_path } => |ctx, sink| ctx.read_workspace_file(&conversation_id, &rel_path, sink.as_ref()).await?),
    async_cmd!("write_workspace_file", Command::WriteWorkspaceFile { conversation_id, rel_path, content, expected_revision } => |ctx, sink| ctx.write_workspace_file(&conversation_id, &rel_path, content, expected_revision.as_deref(), sink.as_ref()).await?),
    async_cmd!("mutate_workspace_entry", Command::MutateWorkspaceEntry { conversation_id, op, rel_path, target_rel_path, confirm_recursive } => |ctx, sink| ctx.mutate_workspace_entry(&conversation_id, op, &rel_path, target_rel_path.as_deref(), confirm_recursive == Some(true), sink.as_ref()).await?),
    async_cmd!("init_workspace_git", Command::InitWorkspaceGit { conversation_id } => |ctx, sink| ctx.init_workspace_git(&conversation_id, sink.as_ref()).await?),
    sync_cmd!("bind_workspace", Command::BindWorkspace { conversation_id, workspace_root } => |ctx| ctx.bind_workspace(&conversation_id, workspace_root.as_deref())?),
    async_cmd!("create_workspace", Command::CreateWorkspace { conversation_id, name } => |ctx, sink| ctx.create_workspace(&conversation_id, name.as_deref(), sink.as_ref()).await?),
    async_cmd!("reveal_workspace", Command::RevealWorkspace { conversation_id } => |ctx| ctx.reveal_workspace(&conversation_id).await?).desktop_only(),
    async_cmd!("get_workspace_status", Command::GetWorkspaceStatus { conversation_id } => |ctx| ctx.get_workspace_status(&conversation_id).await?),
    async_cmd!("create_git_worktree", Command::CreateGitWorktree { conversation_id, branch_name } => |ctx| ctx.create_git_worktree(&conversation_id, &branch_name).await?),
    async_cmd!("get_git_diff", Command::GetGitDiff { conversation_id } => |ctx| ctx.get_git_diff(&conversation_id).await?),
    async_cmd!("get_structured_diff", Command::GetStructuredDiff { conversation_id, scope, checkpoint_id } => |ctx, sink| ctx.get_structured_diff(&conversation_id, scope.as_deref(), checkpoint_id.as_deref(), Some(sink.as_ref())).await?),
    async_cmd!("create_checkpoint", Command::CreateCheckpoint { conversation_id, label } => |ctx| ctx.create_checkpoint(&conversation_id, &label).await?),
    async_cmd!("rollback_checkpoint", Command::RollbackCheckpoint { conversation_id, checkpoint_id, truncate_conversation } => |ctx, sink| ctx.rollback_checkpoint_with_options(&conversation_id, &checkpoint_id, matches!(truncate_conversation, Some(true)), Some(sink.as_ref())).await?),
    async_cmd!("revert_checkpoint_file", Command::RevertCheckpointFile { conversation_id, checkpoint_id, file_path } => |ctx, sink| ctx.revert_checkpoint_file(&conversation_id, &checkpoint_id, &file_path, Some(sink.as_ref())).await?),
    async_cmd!("set_conversation_permission", Command::SetConversationPermission { conversation_id, mode } => |ctx| ctx.set_conversation_permission(&conversation_id, mode).await?),
    async_cmd!("execute_terminal_command", Command::ExecuteTerminalCommand { req } => |ctx, sink| ctx.execute_terminal_command(req, sink).await?),
    async_cmd!("cancel_terminal_command", Command::CancelTerminalCommand { exec_id } => |ctx| ctx.cancel_terminal_command(&exec_id).await?),
    sync_cmd!("get_workflow_state", Command::GetWorkflowState { conversation_id } => |ctx| ctx.get_workflow_state(&conversation_id)?),
    sync_cmd!("save_workflow_plan", Command::SaveWorkflowPlan { state } => |ctx| ctx.save_workflow_plan(state)?),
    async_cmd!("approve_workflow_plan", Command::ApproveWorkflowPlan { conversation_id } => |ctx| ctx.approve_workflow_plan(&conversation_id).await?),
    async_cmd!("advance_workflow_stage", Command::AdvanceWorkflowStage { conversation_id, stage } => |ctx, sink| ctx.advance_workflow_stage_async(&conversation_id, stage, sink).await?),
    sync_cmd!("list_background_tasks", Command::ListBackgroundTasks => |ctx| ctx.list_background_tasks()?),
    async_cmd!("cancel_background_task", Command::CancelBackgroundTask { task_id } => |ctx| ctx.cancel_background_task(&task_id).await?),
    sync_cmd!("list_workspace_hooks", Command::ListWorkspaceHooks { conversation_id } => |ctx| ctx.list_workspace_hooks(&conversation_id)?),
    sync_cmd!("approve_workspace_hooks", Command::ApproveWorkspaceHooks { conversation_id, config_sha256 } => |ctx| ctx.approve_workspace_hooks(&conversation_id, &config_sha256)?),
    async_cmd!("generate_commit_message", Command::GenerateCommitMessage { conversation_id, files } => |ctx| ctx.generate_commit_message(&conversation_id, &files).await?),
    async_cmd!("generate_branch_name", Command::GenerateBranchName { conversation_id, user_message, naming_mode } => |ctx| ctx.generate_branch_name(conversation_id.as_deref(), &user_message, naming_mode.as_deref()).await?),
    async_cmd!("commit_workspace_changes", Command::CommitWorkspaceChanges { conversation_id, subject, body, files } => |ctx, sink| ctx.commit_workspace_changes(&conversation_id, &subject, &body, &files, sink).await?),
    async_cmd!("push_workspace_branch", Command::PushWorkspaceBranch { conversation_id, remote, branch } => |ctx, sink| ctx.push_workspace_branch(&conversation_id, remote.as_deref(), branch.as_deref(), sink).await?),
    async_cmd!("start_prompt_fanout", Command::StartPromptFanout { conversation_id, prompt, targets } => |ctx, sink| ctx.start_prompt_fanout(&conversation_id, &prompt, &targets, sink).await?),
    sync_cmd!("get_fanout_session", Command::GetFanoutSession { session_id, conversation_id } => |ctx| ctx.get_fanout_session(session_id.as_deref(), conversation_id.as_deref())?),
    async_cmd!("merge_fanout_branch", Command::MergeFanoutBranch { session_id, branch_id } => |ctx, sink| ctx.merge_fanout_branch(&session_id, &branch_id, sink).await?),
    async_cmd!("discard_fanout", Command::DiscardFanout { session_id } => |ctx, sink| ctx.discard_fanout(&session_id, sink).await?),
    // --- Card 6.4 (R6): Backend-Persisted Message Queue & Immediate Interrupt (`inject`) ---
    sync_cmd!("list_queued_messages", Command::ListQueuedMessages { conversation_id } => |ctx| ctx.list_queued_messages(&conversation_id)?),
    sync_cmd!("enqueue_message", Command::EnqueueMessage { conversation_id, content, attachments } => |ctx, sink| ctx.enqueue_message(&conversation_id, &content, &attachments, sink)?),
    sync_cmd!("update_queued_message", Command::UpdateQueuedMessage { message_id, content } => |ctx, sink| ctx.update_queued_message(&message_id, &content, sink)?),
    sync_cmd!("delete_queued_message", Command::DeleteQueuedMessage { message_id } => |ctx, sink| ctx.delete_queued_message(&message_id, sink)?),
    sync_cmd!("resume_message_queue", Command::ResumeMessageQueue { conversation_id } => |ctx, sink| ctx.resume_message_queue(&conversation_id, sink)?),
    sync_cmd!("inject_run_message", Command::InjectRunMessage { conversation_id, run_id, content, queued_message_id } => |ctx, sink| ctx.inject_run_message(&conversation_id, run_id.as_deref(), content, queued_message_id.as_deref(), sink)?),
];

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

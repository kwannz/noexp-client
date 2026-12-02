//! Primary Tauri IPC bridge commands routed through the unified static `AppContext::dispatch` table.

use std::sync::Arc;

use serde_json::Value;
use tauri::{AppHandle, Emitter, State};

use app::AppContext;
use app::Command;
use kernel::{
    AppResult, AskDecision, BrowserExecRequest, CapabilityKind, ClientLogEntry, CustomRoleConfig,
    EventSink, GlobalConfig, GuardRuleException, MemoryEntry, MemorySource, PalaceConfig,
    PluginManifest, RetryMessageRequest, RunEvent, SendMessageRequest, SshExecRequest,
    SshHostConfig, UserGuardRule,
};

pub(crate) fn make_tauri_event_sink(app: AppHandle) -> Arc<dyn EventSink> {
    Arc::new(move |event: RunEvent| {
        let name = event.event_name();
        match event.payload_json() {
            Ok(payload) => {
                if let Err(err) = app.emit(name, payload) {
                    tracing::warn!(
                        code = "IPC-002",
                        event = name,
                        error = %err,
                        "Failed to emit Tauri event to webview"
                    );
                }
            }
            Err(err) => {
                tracing::warn!(
                    code = "IPC-003",
                    event = name,
                    error = %err,
                    "Failed to serialize Tauri event payload"
                );
            }
        }
    })
}

pub(crate) async fn dispatch_tauri(
    app: AppHandle,
    state: State<'_, AppContext>,
    cmd: Command,
) -> AppResult<Value> {
    state.dispatch(cmd, make_tauri_event_sink(app)).await
}

#[tauri::command]
pub async fn get_config(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::GetConfig).await
}

#[tauri::command]
pub async fn save_config(
    app: AppHandle,
    state: State<'_, AppContext>,
    config: GlobalConfig,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SaveConfig { config }).await
}

#[tauri::command]
pub async fn list_models(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListModels).await
}

#[tauri::command]
pub async fn sync_gateway_models(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SyncGatewayModels).await
}

#[tauri::command]
pub async fn test_gateway_connection(
    app: AppHandle,
    state: State<'_, AppContext>,
    config: GlobalConfig,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::TestGatewayConnection { config }).await
}

#[tauri::command]
pub async fn list_skills(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListSkills).await
}

#[tauri::command]
pub async fn list_conversations(
    app: AppHandle,
    state: State<'_, AppContext>,
    query: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListConversations { query }).await
}

#[tauri::command]
pub async fn create_conversation(
    app: AppHandle,
    state: State<'_, AppContext>,
    title: Option<String>,
    active_model: Option<String>,
    skill_id: Option<String>,
    workspace_root: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::CreateConversation {
            title,
            active_model,
            skill_id,
            workspace_root,
        },
    )
    .await
}

#[tauri::command]
pub async fn rename_conversation(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    title: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::RenameConversation {
            conversation_id,
            title,
        },
    )
    .await
}

#[tauri::command]
pub async fn update_conversation_model(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    model: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::UpdateConversationModel {
            conversation_id,
            model,
        },
    )
    .await
}

#[tauri::command]
pub async fn update_conversation_skill(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    skill_id: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::UpdateConversationSkill {
            conversation_id,
            skill_id,
        },
    )
    .await
}

#[tauri::command]
pub async fn compact_conversation(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::CompactConversation { conversation_id }).await
}

#[tauri::command]
pub async fn delete_conversation(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DeleteConversation { conversation_id }).await
}

#[tauri::command]
pub async fn get_conversation_tree(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::GetConversationTree { conversation_id }).await
}

#[tauri::command]
pub async fn save_conversation_draft(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    text: String,
    expected_revision: u32,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::SaveConversationDraft {
            conversation_id,
            text,
            expected_revision,
        },
    )
    .await
}

#[tauri::command]
pub async fn switch_branch(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    parent_id: String,
    child_id: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::SwitchBranch {
            conversation_id,
            parent_id,
            child_id,
        },
    )
    .await
}

#[tauri::command]
pub async fn fork_conversation(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    from_message_id: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::ForkConversation {
            conversation_id,
            from_message_id,
        },
    )
    .await
}

#[tauri::command]
pub async fn set_message_muted(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    message_id: String,
    muted: bool,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::SetMessageMuted {
            conversation_id,
            message_id,
            muted,
        },
    )
    .await
}

#[tauri::command]
pub async fn get_token_budget(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::GetTokenBudget { conversation_id }).await
}

#[tauri::command]
pub async fn fetch_stored_output(
    app: AppHandle,
    state: State<'_, AppContext>,
    ref_id: String,
    conversation_id: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::FetchStoredOutput {
            ref_id,
            conversation_id,
        },
    )
    .await
}

#[tauri::command]
pub async fn enhance_prompt(
    app: AppHandle,
    state: State<'_, AppContext>,
    raw_prompt: String,
    skill_id: Option<String>,
    model_id: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::EnhancePrompt {
            raw_prompt,
            skill_id,
            model_id,
        },
    )
    .await
}

#[tauri::command]
pub async fn send_message(
    app: AppHandle,
    state: State<'_, AppContext>,
    req: SendMessageRequest,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SendMessage { req }).await
}

#[tauri::command]
pub async fn retry_message_with_model(
    app: AppHandle,
    state: State<'_, AppContext>,
    req: RetryMessageRequest,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::RetryMessageWithModel { req }).await
}

#[tauri::command]
pub async fn cancel_run(
    app: AppHandle,
    state: State<'_, AppContext>,
    run_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::CancelRun { run_id }).await
}

#[tauri::command]
pub async fn list_group_bots(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListGroupBots { conversation_id }).await
}
#[tauri::command]
pub async fn save_group_bots(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    bots: Vec<kernel::GroupBot>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::SaveGroupBots {
            conversation_id,
            bots,
        },
    )
    .await
}
#[tauri::command]
pub async fn send_group_message(
    app: AppHandle,
    state: State<'_, AppContext>,
    req: kernel::GroupMessageRequest,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SendGroupMessage { req }).await
}
#[tauri::command]
pub async fn cancel_group_round(
    app: AppHandle,
    state: State<'_, AppContext>,
    round_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::CancelGroupRound { round_id }).await
}

#[tauri::command]
pub async fn list_browser_spaces(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListBrowserSpaces).await
}

#[tauri::command]
pub async fn allocate_browser_space(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: Option<String>,
    profile_id: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::AllocateBrowserSpace {
            conversation_id,
            profile_id,
        },
    )
    .await
}

#[tauri::command]
pub async fn release_browser_space(
    app: AppHandle,
    state: State<'_, AppContext>,
    space_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ReleaseBrowserSpace { space_id }).await
}

#[tauri::command]
pub async fn pick_browser_element(
    app: AppHandle,
    state: State<'_, AppContext>,
    space_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::PickBrowserElement { space_id }).await
}

#[tauri::command]
pub async fn execute_browser_script(
    app: AppHandle,
    state: State<'_, AppContext>,
    req: BrowserExecRequest,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ExecuteBrowserScript { req }).await
}

#[tauri::command]
pub async fn list_compaction_segments(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::ListCompactionSegments { conversation_id },
    )
    .await
}

#[tauri::command]
pub async fn restore_compacted_segment(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    segment_id: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::RestoreCompactedSegment {
            conversation_id,
            segment_id,
        },
    )
    .await
}

#[tauri::command]
pub async fn resolve_ask(
    app: AppHandle,
    state: State<'_, AppContext>,
    request_id: String,
    approved: bool,
    note: Option<String>,
    decision: Option<AskDecision>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::ResolveAsk {
            request_id,
            approved,
            note,
            decision,
        },
    )
    .await
}

#[tauri::command]
pub async fn list_pending_asks(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListPendingAsks).await
}

#[tauri::command]
pub async fn list_ssh_config_aliases(
    app: AppHandle,
    state: State<'_, AppContext>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListSshConfigAliases).await
}

#[tauri::command]
pub async fn list_ssh_profiles(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListSshProfiles).await
}

#[tauri::command]
pub async fn save_ssh_profile(
    app: AppHandle,
    state: State<'_, AppContext>,
    profile: SshHostConfig,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SaveSshProfile { profile }).await
}

#[tauri::command]
pub async fn delete_ssh_profile(
    app: AppHandle,
    state: State<'_, AppContext>,
    profile_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DeleteSshProfile { profile_id }).await
}

#[tauri::command]
pub async fn connect_ssh_profile(
    app: AppHandle,
    state: State<'_, AppContext>,
    profile_id: String,
    read_only_mode: bool,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::ConnectSshProfile {
            profile_id,
            read_only_mode: Some(read_only_mode),
        },
    )
    .await
}

#[tauri::command]
pub async fn disconnect_ssh_profile(
    app: AppHandle,
    state: State<'_, AppContext>,
    profile_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DisconnectSshProfile { profile_id }).await
}

#[tauri::command]
pub async fn add_ssh_port_forward(
    app: AppHandle,
    state: State<'_, AppContext>,
    profile_id: String,
    local_port: u16,
    remote_port: u16,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::AddSshPortForward {
            profile_id,
            local_port,
            remote_port,
        },
    )
    .await
}

#[tauri::command]
pub async fn cancel_ssh_port_forward(
    app: AppHandle,
    state: State<'_, AppContext>,
    profile_id: String,
    local_port: u16,
    remote_port: u16,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::CancelSshPortForward {
            profile_id,
            local_port,
            remote_port,
        },
    )
    .await
}

#[tauri::command]
pub async fn execute_ssh_command(
    app: AppHandle,
    state: State<'_, AppContext>,
    req: SshExecRequest,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ExecuteSshCommand { req }).await
}

#[tauri::command]
pub async fn bind_conversation_ssh(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    profile_id: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::BindConversationSsh {
            conversation_id,
            profile_id,
        },
    )
    .await
}

#[tauri::command]
pub async fn get_run_trace(
    app: AppHandle,
    state: State<'_, AppContext>,
    run_id: Option<String>,
    conversation_id: Option<String>,
    limit: Option<u32>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::GetRunTrace {
            run_id,
            conversation_id,
            limit,
        },
    )
    .await
}

#[tauri::command]
pub async fn report_client_log(
    app: AppHandle,
    state: State<'_, AppContext>,
    entry: ClientLogEntry,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ReportClientLog { entry }).await
}

#[tauri::command]
pub async fn list_palaces(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListPalaces).await
}

#[tauri::command]
pub async fn save_palace(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace: PalaceConfig,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SavePalace { palace }).await
}

#[tauri::command]
pub async fn delete_palace(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DeletePalace { palace_id }).await
}

#[tauri::command]
pub async fn mount_palaces(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    palace_ids: Vec<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::MountPalaces {
            conversation_id,
            palace_ids,
        },
    )
    .await
}

#[tauri::command]
pub async fn list_mounted_palaces(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListMountedPalaces { conversation_id }).await
}

#[tauri::command]
pub async fn list_memories(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
    room: Option<String>,
    query: Option<String>,
    limit: Option<u32>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::ListMemories {
            palace_id,
            room,
            query,
            limit,
        },
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn remember_entry(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
    room: String,
    content: String,
    conversation_id: Option<String>,
    message_id: Option<String>,
    source: Option<MemorySource>,
) -> AppResult<Value> {
    let resolved_source = match source {
        Some(s) => s,
        None => MemorySource::ExplicitUser,
    };
    dispatch_tauri(
        app,
        state,
        Command::RememberEntry {
            palace_id,
            room,
            content,
            conversation_id,
            message_id,
            source: resolved_source,
        },
    )
    .await
}

#[tauri::command]
pub async fn delete_memory(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
    entry_id: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::DeleteMemory {
            palace_id,
            entry_id,
        },
    )
    .await
}

#[tauri::command]
pub async fn export_palace(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ExportPalace { palace_id }).await
}

#[tauri::command]
pub async fn import_palace(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
    entries: Vec<MemoryEntry>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ImportPalace { palace_id, entries }).await
}

#[tauri::command]
pub async fn rebuild_palace_index(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::RebuildPalaceIndex { palace_id }).await
}

#[tauri::command]
pub async fn list_browser_profiles(
    app: AppHandle,
    state: State<'_, AppContext>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListBrowserProfiles).await
}

#[tauri::command]
pub async fn cancel_browser_exec(
    app: AppHandle,
    state: State<'_, AppContext>,
    space_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::CancelBrowserExec { space_id }).await
}

#[tauri::command]
pub async fn list_site_permissions(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListSitePermissions { conversation_id }).await
}

#[tauri::command]
pub async fn revoke_site_permission(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    origin: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::RevokeSitePermission {
            conversation_id,
            origin,
        },
    )
    .await
}

#[tauri::command]
pub async fn list_conversation_capabilities(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::ListConversationCapabilities { conversation_id },
    )
    .await
}

#[tauri::command]
pub async fn revoke_conversation_capability(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    capability: CapabilityKind,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::RevokeConversationCapability {
            conversation_id,
            capability,
        },
    )
    .await
}

#[tauri::command]
pub async fn list_plugins(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListPlugins).await
}

#[tauri::command]
pub async fn register_plugin_manifest(
    app: AppHandle,
    state: State<'_, AppContext>,
    manifest: PluginManifest,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::RegisterPluginManifest { manifest }).await
}

#[tauri::command]
pub async fn approve_plugin_start(
    app: AppHandle,
    state: State<'_, AppContext>,
    plugin_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ApprovePluginStart { plugin_id }).await
}

#[tauri::command]
pub async fn enable_plugin_tools(
    app: AppHandle,
    state: State<'_, AppContext>,
    plugin_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::EnablePluginTools { plugin_id }).await
}

#[tauri::command]
pub async fn disable_plugin(
    app: AppHandle,
    state: State<'_, AppContext>,
    plugin_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DisablePlugin { plugin_id }).await
}

#[tauri::command]
pub async fn delete_plugin(
    app: AppHandle,
    state: State<'_, AppContext>,
    plugin_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DeletePlugin { plugin_id }).await
}

#[tauri::command]
pub async fn set_plugin_tool_auto_approve(
    app: AppHandle,
    state: State<'_, AppContext>,
    plugin_id: String,
    tool_name: String,
    auto_approve: bool,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::SetPluginToolAutoApprove {
            plugin_id,
            tool_name,
            auto_approve,
        },
    )
    .await
}

#[tauri::command]
pub async fn list_guard_rules(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListGuardRules).await
}

#[tauri::command]
pub async fn save_user_guard_rule(
    app: AppHandle,
    state: State<'_, AppContext>,
    rule: UserGuardRule,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SaveUserGuardRule { rule }).await
}

#[tauri::command]
pub async fn delete_user_guard_rule(
    app: AppHandle,
    state: State<'_, AppContext>,
    rule_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DeleteUserGuardRule { rule_id }).await
}

#[tauri::command]
pub async fn save_rule_exception(
    app: AppHandle,
    state: State<'_, AppContext>,
    exception: GuardRuleException,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SaveRuleException { exception }).await
}

#[tauri::command]
pub async fn delete_rule_exception(
    app: AppHandle,
    state: State<'_, AppContext>,
    exception_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DeleteRuleException { exception_id }).await
}

#[tauri::command]
pub async fn reset_guard_rules(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ResetGuardRules).await
}

#[tauri::command]
pub async fn list_agent_roles(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListAgentRoles).await
}

#[tauri::command]
pub async fn save_custom_role(
    app: AppHandle,
    state: State<'_, AppContext>,
    role: CustomRoleConfig,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SaveCustomRole { role }).await
}

#[tauri::command]
pub async fn delete_custom_role(
    app: AppHandle,
    state: State<'_, AppContext>,
    role_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DeleteCustomRole { role_id }).await
}

#[tauri::command]
pub async fn run_diagnose(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::RunDiagnose).await
}

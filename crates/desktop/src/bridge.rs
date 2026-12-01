use std::sync::Arc;

use tauri::{AppHandle, Emitter, State};

use app::AppContext;
use kernel::{
    AgentRoleInfo, AppResult, ApprovalDecision, ApprovalRequest, BrowserExecRequest,
    BrowserExecResult, BrowserProfileInfo, BrowserSpaceState, CapabilityKind, ClientLogEntry,
    CompactionSegment, Conversation, ConversationCapability, ConversationPalaceMount,
    ConversationTreeView, CustomRoleConfig, DiagnoseReport, EventSink, GlobalConfig,
    GuardRuleException, GuardRulesSnapshot, HarnessEvent, MemoryEntry, MemorySource, ModelSpec,
    OffloadedRef, PalaceConfig, PluginManifest, PluginRecord, PromptEnhanceResult,
    RetryMessageRequest, RunStartedResponse, RunTraceEvent, ScenarioPreset, SendMessageRequest,
    SitePermission, SshConfigAlias, SshExecRequest, SshExecResult, SshHostConfig, SshHostSummary,
    TelemetryConfig, TelemetryMode, TelemetryPreview, TokenBudget, UserGuardRule,
};

pub(crate) fn make_tauri_event_sink(app: AppHandle) -> Arc<dyn EventSink> {
    Arc::new(move |event: HarnessEvent| {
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

#[tauri::command]
pub fn get_config(state: State<'_, AppContext>) -> AppResult<GlobalConfig> {
    state.get_config()
}

#[tauri::command]
pub fn save_config(state: State<'_, AppContext>, config: GlobalConfig) -> AppResult<GlobalConfig> {
    state.save_config(&config)
}

#[tauri::command]
pub fn list_models(state: State<'_, AppContext>) -> AppResult<Vec<ModelSpec>> {
    state.list_models()
}

#[tauri::command]
pub async fn sync_gateway_models(state: State<'_, AppContext>) -> AppResult<Vec<ModelSpec>> {
    state.sync_gateway_models().await
}

#[tauri::command]
pub async fn test_gateway_connection(
    state: State<'_, AppContext>,
    config: GlobalConfig,
) -> AppResult<Vec<ModelSpec>> {
    state.test_gateway_connection(&config).await
}

#[tauri::command]
pub fn list_presets(state: State<'_, AppContext>) -> AppResult<Vec<ScenarioPreset>> {
    state.list_presets()
}

#[tauri::command]
pub fn list_conversations(
    state: State<'_, AppContext>,
    query: Option<String>,
) -> AppResult<Vec<Conversation>> {
    state.list_conversations(query.as_deref())
}

#[tauri::command]
pub fn create_conversation(
    state: State<'_, AppContext>,
    title: Option<String>,
    model: Option<String>,
    preset_id: Option<String>,
) -> AppResult<Conversation> {
    state.create_conversation(title, model, preset_id)
}

#[tauri::command]
pub fn rename_conversation(
    state: State<'_, AppContext>,
    conversation_id: String,
    title: String,
) -> AppResult<Conversation> {
    state.rename_conversation(&conversation_id, &title)
}

#[tauri::command]
pub fn update_conversation_model(
    state: State<'_, AppContext>,
    conversation_id: String,
    model: String,
) -> AppResult<Conversation> {
    state.update_conversation_model(&conversation_id, &model)
}

#[tauri::command]
pub fn update_conversation_preset(
    state: State<'_, AppContext>,
    conversation_id: String,
    preset_id: Option<String>,
) -> AppResult<Conversation> {
    state.update_conversation_preset(&conversation_id, preset_id.as_deref())
}

#[tauri::command]
pub async fn compact_conversation(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<ConversationTreeView> {
    state.compact_conversation(&conversation_id).await
}

#[tauri::command]
pub async fn delete_conversation(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<bool> {
    state.delete_conversation(&conversation_id).await
}

#[tauri::command]
pub fn get_conversation_tree(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<ConversationTreeView> {
    state.get_conversation_tree(&conversation_id)
}

#[tauri::command]
pub fn switch_branch(
    state: State<'_, AppContext>,
    conversation_id: String,
    parent_id: String,
    child_id: String,
) -> AppResult<ConversationTreeView> {
    state.switch_branch(&conversation_id, &parent_id, &child_id)
}

#[tauri::command]
pub fn fork_conversation(
    state: State<'_, AppContext>,
    conversation_id: String,
    from_message_id: String,
) -> AppResult<Conversation> {
    state.fork_conversation(&conversation_id, &from_message_id)
}

#[tauri::command]
pub fn set_message_muted(
    state: State<'_, AppContext>,
    conversation_id: String,
    message_id: String,
    muted: bool,
) -> AppResult<TokenBudget> {
    state.set_message_muted(&conversation_id, &message_id, muted)
}

#[tauri::command]
pub fn get_token_budget(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<TokenBudget> {
    state.get_token_budget(&conversation_id)
}

#[tauri::command]
pub fn fetch_offloaded_ref(state: State<'_, AppContext>, ref_id: String) -> AppResult<OffloadedRef> {
    state.fetch_offloaded_ref(&ref_id)
}

#[tauri::command]
pub async fn enhance_prompt(
    state: State<'_, AppContext>,
    raw_prompt: String,
    preset_id: Option<String>,
    model_id: Option<String>,
) -> AppResult<PromptEnhanceResult> {
    state
        .enhance_prompt(&raw_prompt, preset_id.as_deref(), model_id.as_deref())
        .await
}

#[tauri::command]
pub async fn send_message(
    app: AppHandle,
    state: State<'_, AppContext>,
    req: SendMessageRequest,
) -> AppResult<RunStartedResponse> {
    state.send_message(req, make_tauri_event_sink(app))
}

#[tauri::command]
pub async fn retry_message_with_model(
    app: AppHandle,
    state: State<'_, AppContext>,
    req: RetryMessageRequest,
) -> AppResult<RunStartedResponse> {
    state.retry_message_with_model(req, make_tauri_event_sink(app))
}

#[tauri::command]
pub async fn cancel_run(state: State<'_, AppContext>, run_id: String) -> AppResult<bool> {
    Ok(state.cancel_run(&run_id))
}

#[tauri::command]
pub async fn list_browser_spaces(state: State<'_, AppContext>) -> AppResult<Vec<BrowserSpaceState>> {
    state.list_browser_spaces().await
}

#[tauri::command]
pub async fn allocate_browser_space(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: Option<String>,
    profile_id: Option<String>,
) -> AppResult<BrowserSpaceState> {
    let sink = make_tauri_event_sink(app);
    state
        .allocate_browser_space_with_profile(conversation_id, profile_id, sink.as_ref())
        .await
}

#[tauri::command]
pub async fn release_browser_space(
    state: State<'_, AppContext>,
    space_id: String,
) -> AppResult<bool> {
    state.release_browser_space(&space_id).await
}

#[tauri::command]
pub async fn execute_browser_script(
    app: AppHandle,
    state: State<'_, AppContext>,
    req: BrowserExecRequest,
) -> AppResult<BrowserExecResult> {
    let sink = make_tauri_event_sink(app);
    state.execute_browser_script(req, sink.as_ref()).await
}

#[tauri::command]
pub fn list_compaction_segments(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Vec<CompactionSegment>> {
    state.list_compaction_segments(&conversation_id)
}

#[tauri::command]
pub fn restore_compacted_segment(
    state: State<'_, AppContext>,
    conversation_id: String,
    segment_id: String,
) -> AppResult<ConversationTreeView> {
    state.restore_compacted_segment(&conversation_id, &segment_id)
}

#[tauri::command]
pub async fn resolve_approval(
    app: AppHandle,
    state: State<'_, AppContext>,
    request_id: String,
    approved: bool,
    note: Option<String>,
    decision: Option<ApprovalDecision>,
) -> AppResult<bool> {
    let sink = make_tauri_event_sink(app);
    state.resolve_approval_with_decision(&request_id, approved, note, decision, sink.as_ref())
}

#[tauri::command]
pub async fn list_pending_approvals(
    state: State<'_, AppContext>,
) -> AppResult<Vec<ApprovalRequest>> {
    Ok(state.list_pending_approvals())
}

#[tauri::command]
pub fn list_ssh_config_aliases(state: State<'_, AppContext>) -> AppResult<Vec<SshConfigAlias>> {
    state.list_ssh_config_aliases()
}

#[tauri::command]
pub async fn list_ssh_profiles(state: State<'_, AppContext>) -> AppResult<Vec<SshHostSummary>> {
    state.list_ssh_profiles().await
}

#[tauri::command]
pub async fn save_ssh_profile(
    app: AppHandle,
    state: State<'_, AppContext>,
    profile: SshHostConfig,
) -> AppResult<SshHostSummary> {
    let sink = make_tauri_event_sink(app);
    state.save_ssh_profile(&profile, sink.as_ref()).await
}

#[tauri::command]
pub fn delete_ssh_profile(state: State<'_, AppContext>, profile_id: String) -> AppResult<bool> {
    state.delete_ssh_profile(&profile_id)
}

#[tauri::command]
pub async fn connect_ssh_profile(
    app: AppHandle,
    state: State<'_, AppContext>,
    profile_id: String,
    read_only_mode: bool,
) -> AppResult<SshHostSummary> {
    let sink = make_tauri_event_sink(app);
    state
        .connect_ssh_profile(&profile_id, read_only_mode, sink.as_ref())
        .await
}

#[tauri::command]
pub async fn disconnect_ssh_profile(
    app: AppHandle,
    state: State<'_, AppContext>,
    profile_id: String,
) -> AppResult<SshHostSummary> {
    let sink = make_tauri_event_sink(app);
    state
        .disconnect_ssh_profile(&profile_id, sink.as_ref())
        .await
}

#[tauri::command]
pub async fn execute_ssh_command(
    app: AppHandle,
    state: State<'_, AppContext>,
    req: SshExecRequest,
) -> AppResult<SshExecResult> {
    let sink = make_tauri_event_sink(app);
    state.execute_ssh_command(req, sink.as_ref()).await
}

#[tauri::command]
pub fn get_run_trace(
    state: State<'_, AppContext>,
    run_id: Option<String>,
    conversation_id: Option<String>,
    limit: Option<u32>,
) -> AppResult<Vec<RunTraceEvent>> {
    state.get_run_trace(run_id.as_deref(), conversation_id.as_deref(), limit)
}

#[tauri::command]
pub fn report_client_log(
    state: State<'_, AppContext>,
    entry: ClientLogEntry,
) -> AppResult<bool> {
    state.report_client_log(&entry)
}

#[tauri::command]
pub fn list_palaces(state: State<'_, AppContext>) -> AppResult<Vec<PalaceConfig>> {
    state.list_palaces()
}

#[tauri::command]
pub fn save_palace(state: State<'_, AppContext>, palace: PalaceConfig) -> AppResult<PalaceConfig> {
    state.save_palace(&palace)
}

#[tauri::command]
pub fn delete_palace(state: State<'_, AppContext>, palace_id: String) -> AppResult<bool> {
    state.delete_palace(&palace_id)
}

#[tauri::command]
pub fn mount_palaces(
    state: State<'_, AppContext>,
    conversation_id: String,
    palace_ids: Vec<String>,
) -> AppResult<Vec<ConversationPalaceMount>> {
    state.mount_palaces(&conversation_id, &palace_ids)
}

#[tauri::command]
pub fn list_mounted_palaces(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Vec<ConversationPalaceMount>> {
    state.list_mounted_palaces(&conversation_id)
}

#[tauri::command]
pub async fn list_memories(
    state: State<'_, AppContext>,
    palace_id: String,
    room: Option<String>,
    query: Option<String>,
    limit: Option<u32>,
) -> AppResult<Vec<MemoryEntry>> {
    state
        .list_memories(&palace_id, room.as_deref(), query.as_deref(), limit)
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
) -> AppResult<MemoryEntry> {
    let sink = make_tauri_event_sink(app);
    state
        .remember_entry(
            &palace_id,
            &room,
            &content,
            conversation_id,
            message_id,
            source.unwrap_or(MemorySource::ExplicitUser),
            sink.as_ref(),
        )
        .await
}

#[tauri::command]
pub async fn delete_memory(
    state: State<'_, AppContext>,
    palace_id: String,
    entry_id: String,
) -> AppResult<bool> {
    state.delete_memory(&palace_id, &entry_id).await
}

#[tauri::command]
pub async fn export_palace(
    state: State<'_, AppContext>,
    palace_id: String,
) -> AppResult<Vec<MemoryEntry>> {
    state.export_palace(&palace_id).await
}

#[tauri::command]
pub async fn import_palace(
    state: State<'_, AppContext>,
    palace_id: String,
    entries: Vec<MemoryEntry>,
) -> AppResult<usize> {
    state.import_palace(&palace_id, &entries).await
}

#[tauri::command]
pub async fn rebuild_palace_index(
    state: State<'_, AppContext>,
    palace_id: String,
) -> AppResult<usize> {
    state.rebuild_palace_index(&palace_id).await
}

#[tauri::command]
pub async fn list_browser_profiles(
    state: State<'_, AppContext>,
) -> AppResult<Vec<BrowserProfileInfo>> {
    state.list_browser_profiles().await
}

#[tauri::command]
pub async fn cancel_browser_exec(
    state: State<'_, AppContext>,
    space_id: String,
) -> AppResult<bool> {
    state.cancel_browser_exec(&space_id).await
}

#[tauri::command]
pub fn list_site_permissions(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Vec<SitePermission>> {
    state.list_site_permissions(&conversation_id)
}

#[tauri::command]
pub fn revoke_site_permission(
    state: State<'_, AppContext>,
    conversation_id: String,
    origin: String,
) -> AppResult<bool> {
    state.revoke_site_permission(&conversation_id, &origin)
}

#[tauri::command]
pub fn list_conversation_capabilities(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Vec<ConversationCapability>> {
    state.list_conversation_capabilities(&conversation_id)
}

#[tauri::command]
pub fn revoke_conversation_capability(
    state: State<'_, AppContext>,
    conversation_id: String,
    capability: CapabilityKind,
) -> AppResult<bool> {
    state.revoke_conversation_capability(&conversation_id, capability)
}

// --- Stage 7 Tauri commands ---

#[tauri::command]
pub fn list_plugins(state: State<'_, AppContext>) -> AppResult<Vec<PluginRecord>> {
    state.list_plugins()
}

#[tauri::command]
pub fn register_plugin_manifest(
    state: State<'_, AppContext>,
    manifest: PluginManifest,
) -> AppResult<PluginRecord> {
    state.register_plugin_manifest(manifest)
}

#[tauri::command]
pub async fn approve_plugin_start(
    state: State<'_, AppContext>,
    plugin_id: String,
) -> AppResult<PluginRecord> {
    state.approve_plugin_start(&plugin_id).await
}

#[tauri::command]
pub fn enable_plugin_tools(
    state: State<'_, AppContext>,
    plugin_id: String,
) -> AppResult<PluginRecord> {
    state.enable_plugin_tools(&plugin_id)
}

#[tauri::command]
pub async fn disable_plugin(
    state: State<'_, AppContext>,
    plugin_id: String,
) -> AppResult<PluginRecord> {
    state.disable_plugin(&plugin_id).await
}

#[tauri::command]
pub async fn delete_plugin(state: State<'_, AppContext>, plugin_id: String) -> AppResult<bool> {
    state.delete_plugin(&plugin_id).await
}

#[tauri::command]
pub fn set_plugin_tool_auto_approve(
    state: State<'_, AppContext>,
    plugin_id: String,
    tool_name: String,
    auto_approve: bool,
) -> AppResult<PluginRecord> {
    state.set_plugin_tool_auto_approve(&plugin_id, &tool_name, auto_approve)
}

#[tauri::command]
pub fn list_guard_rules(state: State<'_, AppContext>) -> AppResult<GuardRulesSnapshot> {
    state.list_guard_rules()
}

#[tauri::command]
pub fn save_user_guard_rule(
    state: State<'_, AppContext>,
    rule: UserGuardRule,
) -> AppResult<UserGuardRule> {
    state.save_user_guard_rule(rule)
}

#[tauri::command]
pub fn delete_user_guard_rule(state: State<'_, AppContext>, rule_id: String) -> AppResult<bool> {
    state.delete_user_guard_rule(&rule_id)
}

#[tauri::command]
pub fn save_rule_exception(
    state: State<'_, AppContext>,
    exception: GuardRuleException,
) -> AppResult<GuardRuleException> {
    state.save_rule_exception(exception)
}

#[tauri::command]
pub fn delete_rule_exception(
    state: State<'_, AppContext>,
    exception_id: String,
) -> AppResult<bool> {
    state.delete_rule_exception(&exception_id)
}

#[tauri::command]
pub fn reset_guard_rules(state: State<'_, AppContext>) -> AppResult<GuardRulesSnapshot> {
    state.reset_guard_rules()
}

#[tauri::command]
pub fn list_agent_roles(state: State<'_, AppContext>) -> AppResult<Vec<AgentRoleInfo>> {
    state.list_agent_roles()
}

#[tauri::command]
pub fn save_custom_role(
    state: State<'_, AppContext>,
    role: CustomRoleConfig,
) -> AppResult<CustomRoleConfig> {
    state.save_custom_role(role)
}

#[tauri::command]
pub fn delete_custom_role(state: State<'_, AppContext>, role_id: String) -> AppResult<bool> {
    state.delete_custom_role(&role_id)
}

#[tauri::command]
pub fn get_telemetry_config(state: State<'_, AppContext>) -> AppResult<TelemetryConfig> {
    state.get_telemetry_config()
}

#[tauri::command]
pub fn save_telemetry_config(
    state: State<'_, AppContext>,
    config: TelemetryConfig,
) -> AppResult<TelemetryConfig> {
    state.save_telemetry_config(config)
}

#[tauri::command]
pub fn preview_telemetry_payload(
    state: State<'_, AppContext>,
    mode: Option<TelemetryMode>,
) -> AppResult<TelemetryPreview> {
    state.preview_telemetry_payload(mode)
}

#[tauri::command]
pub async fn flush_telemetry_now(state: State<'_, AppContext>) -> AppResult<bool> {
    state.flush_telemetry_now().await
}

#[tauri::command]
pub async fn run_diagnose(state: State<'_, AppContext>) -> AppResult<DiagnoseReport> {
    state.run_diagnose().await
}

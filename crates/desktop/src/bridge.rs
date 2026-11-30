use std::sync::Arc;

use tauri::{AppHandle, Emitter, State};

use app::AppContext;
use kernel::{
    AppResult, ApprovalDecision, ApprovalRequest, BrowserExecRequest, BrowserExecResult,
    BrowserSpaceState, ClientLogEntry, CompactionSegment, Conversation, ConversationTreeView,
    EnhancePromptResponse, EventSink, GlobalConfig, HarnessEvent, ModelSpec, OffloadedRef,
    RetryMessageRequest, RunStartedResponse, RunTraceEvent, ScenarioPreset, SendMessageRequest,
    SshConfigAlias, SshExecRequest, SshExecResult, SshHostConfig, SshHostSummary, TokenBudget,
};

fn make_tauri_event_sink(app: AppHandle) -> Arc<dyn EventSink> {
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
pub fn compact_conversation(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<ConversationTreeView> {
    state.compact_conversation(&conversation_id)
}

#[tauri::command]
pub fn delete_conversation(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<bool> {
    state.delete_conversation(&conversation_id)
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
) -> AppResult<EnhancePromptResponse> {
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
) -> AppResult<BrowserSpaceState> {
    let sink = make_tauri_event_sink(app);
    state
        .allocate_browser_space(conversation_id, sink.as_ref())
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
    let (eff_approved, eff_note) = match decision {
        Some(ApprovalDecision::ApproveOnce | ApprovalDecision::ApproveForRun) => (true, note),
        Some(ApprovalDecision::Deny { note: deny_note }) => (false, deny_note.or(note)),
        None => (approved, note),
    };
    state.resolve_approval(&request_id, eff_approved, eff_note, sink.as_ref())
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

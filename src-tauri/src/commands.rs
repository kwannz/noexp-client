use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::browser::{BrowserDriver, EgoLiteDriver};
use crate::context::{
    mmr_select, rrf_fuse, TreeEngine, DEFAULT_OFFLOAD_INLINE_CHARS, DEFAULT_RRF_K,
};
use crate::error::AppResult;
use crate::harness::guardrails::{assess_browser_actions, assess_ssh_command, ApprovalGate};
use crate::harness::{sync_gateway_models as fetch_gateway_models, EventSink, HarnessEvent, HarnessRunner};
use crate::models::{
    default_models, ApprovalRequest, BrowserExecRequest, BrowserExecResult, BrowserSpaceState,
    BrowserSpaceStatus, Conversation, ConversationTreeView, EnhancePromptResponse, GlobalConfig,
    ModelSpec, OffloadedRef, RagDoc, RetryMessageRequest, RunStartedResponse, ScenarioPreset,
    SendMessageRequest, SshExecRequest, SshExecResult, SshProfile, TokenBudget,
};
use crate::prompt::enhance_prompt_via_gateway;
use crate::ssh::SshManager;
use crate::storage::SqliteStore;

const EVENT_HITL_APPROVAL_REQUIRED: &str = "hitl:approval_required";
const EVENT_HITL_APPROVAL_RESOLVED: &str = "hitl:approval_resolved";
const EVENT_BROWSER_SPACE_UPDATED: &str = "browser:space_updated";
const EVENT_SSH_STATUS_UPDATED: &str = "ssh:status_updated";
const APPROVAL_TIMEOUT_SECS: u64 = 300;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct HitlApprovalResolvedPayload {
    request_id: String,
    approved: bool,
    note: Option<String>,
}

pub struct AppState {
    pub store: Arc<SqliteStore>,
    pub tree: Arc<TreeEngine>,
    pub runner: HarnessRunner,
    pub browser: Arc<dyn BrowserDriver>,
    pub approval_gate: Arc<ApprovalGate>,
    pub ssh: Arc<SshManager>,
}

impl AppState {
    pub fn new(store: SqliteStore) -> Self {
        let store = Arc::new(store);
        let tree = Arc::new(TreeEngine::new((*store).clone()));
        let browser: Arc<dyn BrowserDriver> = Arc::new(EgoLiteDriver::default());
        let approval_gate = Arc::new(ApprovalGate::new());
        let ssh = Arc::new(SshManager::with_system_ssh(Arc::clone(&store)));
        let runner = HarnessRunner::with_tools(
            Arc::clone(&store),
            Arc::clone(&tree),
            Arc::clone(&browser),
            Arc::clone(&approval_gate),
            Arc::clone(&ssh),
        );
        Self {
            store,
            tree,
            runner,
            browser,
            approval_gate,
            ssh,
        }
    }
}

fn make_tauri_event_sink(app: AppHandle) -> Arc<dyn EventSink> {
    Arc::new(move |event: HarnessEvent| {
        if let Ok(payload) = event.payload_json() {
            let _ = app.emit(event.event_name(), payload);
        }
    })
}

async fn emit_space_snapshot(app: &AppHandle, browser: &Arc<dyn BrowserDriver>, space_id: &str) {
    if let Ok(spaces) = browser.list_spaces().await {
        if let Some(space) = spaces.into_iter().find(|s| s.space_id == space_id) {
            let _ = app.emit(EVENT_BROWSER_SPACE_UPDATED, space);
        }
    }
}

// --- Sprint 1: Config, Models, Presets, Conversations & Context Tree ---

#[tauri::command]
pub fn get_config(state: State<'_, AppState>) -> AppResult<GlobalConfig> {
    state.store.get_config()
}

#[tauri::command]
pub fn save_config(state: State<'_, AppState>, config: GlobalConfig) -> AppResult<GlobalConfig> {
    state.store.save_config(&config)
}

#[tauri::command]
pub fn list_models() -> AppResult<Vec<ModelSpec>> {
    Ok(default_models())
}

#[tauri::command]
pub async fn sync_gateway_models(state: State<'_, AppState>) -> AppResult<Vec<ModelSpec>> {
    let config = state.store.get_config()?;
    fetch_gateway_models(state.runner.client(), &config).await
}

#[tauri::command]
pub fn list_presets(state: State<'_, AppState>) -> AppResult<Vec<ScenarioPreset>> {
    state.store.list_presets()
}

#[tauri::command]
pub fn list_conversations(
    state: State<'_, AppState>,
    query: Option<String>,
) -> AppResult<Vec<Conversation>> {
    state.store.list_conversations(query.as_deref())
}

#[tauri::command]
pub fn create_conversation(
    state: State<'_, AppState>,
    title: Option<String>,
    model: Option<String>,
    preset_id: Option<String>,
) -> AppResult<Conversation> {
    state.store.create_conversation(title, model, preset_id)
}

#[tauri::command]
pub fn rename_conversation(
    state: State<'_, AppState>,
    conversation_id: String,
    title: String,
) -> AppResult<Conversation> {
    state.store.rename_conversation(&conversation_id, &title)
}

#[tauri::command]
pub fn update_conversation_model(
    state: State<'_, AppState>,
    conversation_id: String,
    model: String,
) -> AppResult<Conversation> {
    state
        .store
        .update_conversation_model(&conversation_id, &model)
}

#[tauri::command]
pub fn update_conversation_preset(
    state: State<'_, AppState>,
    conversation_id: String,
    preset_id: Option<String>,
) -> AppResult<Conversation> {
    state
        .store
        .update_conversation_preset(&conversation_id, preset_id.as_deref())
}

#[tauri::command]
pub fn compact_conversation(
    state: State<'_, AppState>,
    conversation_id: String,
) -> AppResult<ConversationTreeView> {
    state.tree.compact_conversation(&conversation_id)
}

#[tauri::command]
pub fn delete_conversation(
    state: State<'_, AppState>,
    conversation_id: String,
) -> AppResult<bool> {
    state.store.delete_conversation(&conversation_id)
}

#[tauri::command]
pub fn get_conversation_tree(
    state: State<'_, AppState>,
    conversation_id: String,
) -> AppResult<ConversationTreeView> {
    state.tree.get_tree_view(&conversation_id)
}

#[tauri::command]
pub fn switch_branch(
    state: State<'_, AppState>,
    conversation_id: String,
    parent_id: String,
    child_id: String,
) -> AppResult<ConversationTreeView> {
    state
        .tree
        .switch_branch(&conversation_id, &parent_id, &child_id)
}

#[tauri::command]
pub fn fork_conversation(
    state: State<'_, AppState>,
    conversation_id: String,
    from_message_id: String,
) -> AppResult<Conversation> {
    state
        .tree
        .fork_conversation(&conversation_id, &from_message_id)
}

#[tauri::command]
pub fn set_message_muted(
    state: State<'_, AppState>,
    conversation_id: String,
    message_id: String,
    muted: bool,
) -> AppResult<TokenBudget> {
    state
        .tree
        .set_message_muted(&conversation_id, &message_id, muted)
}

#[tauri::command]
pub fn get_token_budget(
    state: State<'_, AppState>,
    conversation_id: String,
) -> AppResult<TokenBudget> {
    state.tree.get_token_budget(&conversation_id)
}

#[tauri::command]
pub fn fetch_offloaded_ref(state: State<'_, AppState>, ref_id: String) -> AppResult<OffloadedRef> {
    state.store.get_offloaded_ref(&ref_id)
}

#[tauri::command]
pub fn rag_fuse_and_select(
    lists: Vec<Vec<RagDoc>>,
    lambda: f32,
    budget_tokens: usize,
    limit: usize,
) -> AppResult<Vec<RagDoc>> {
    let fused = rrf_fuse(&lists, DEFAULT_RRF_K, limit.max(1));
    let selected = mmr_select(&fused, lambda, budget_tokens);
    Ok(selected)
}

// --- Sprint 2: Prompt Enhancer & Streaming Harness ---

#[tauri::command]
pub async fn enhance_prompt(
    state: State<'_, AppState>,
    raw_prompt: String,
    preset_id: Option<String>,
    model_id: Option<String>,
) -> AppResult<EnhancePromptResponse> {
    let mut config = state.store.get_config()?;
    if let Some(mid) = model_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        config.default_model = mid.to_string();
    }
    let preset = match preset_id.as_deref() {
        Some(pid) if !pid.trim().is_empty() => state.store.get_preset(pid)?,
        _ => None,
    };
    enhance_prompt_via_gateway(state.runner.client(), &config, &raw_prompt, preset.as_ref()).await
}

#[tauri::command]
pub async fn send_message(
    app: AppHandle,
    state: State<'_, AppState>,
    req: SendMessageRequest,
) -> AppResult<RunStartedResponse> {
    let sink = make_tauri_event_sink(app);
    state.runner.spawn_send_message(req, sink)
}

#[tauri::command]
pub async fn retry_message_with_model(
    app: AppHandle,
    state: State<'_, AppState>,
    req: RetryMessageRequest,
) -> AppResult<RunStartedResponse> {
    let sink = make_tauri_event_sink(app);
    state.runner.spawn_retry_message(req, sink)
}

#[tauri::command]
pub async fn cancel_run(state: State<'_, AppState>, run_id: String) -> AppResult<bool> {
    Ok(state.runner.cancel_run(&run_id))
}

// --- Sprint 3: ego lite Multi-Space Browser & HITL Guardrails ---

#[tauri::command]
pub async fn list_browser_spaces(state: State<'_, AppState>) -> AppResult<Vec<BrowserSpaceState>> {
    state.browser.list_spaces().await
}

#[tauri::command]
pub async fn check_browser_health(state: State<'_, AppState>) -> AppResult<String> {
    state.browser.health_check().await
}

#[tauri::command]
pub async fn allocate_browser_space(
    app: AppHandle,
    state: State<'_, AppState>,
    conversation_id: Option<String>,
) -> AppResult<BrowserSpaceState> {
    let space = state.browser.allocate_space(conversation_id).await?;
    let _ = app.emit(EVENT_BROWSER_SPACE_UPDATED, &space);
    Ok(space)
}

#[tauri::command]
pub async fn release_browser_space(
    state: State<'_, AppState>,
    space_id: String,
) -> AppResult<bool> {
    state.browser.release_space(&space_id).await
}

#[tauri::command]
pub async fn execute_browser_script(
    app: AppHandle,
    state: State<'_, AppState>,
    req: BrowserExecRequest,
) -> AppResult<BrowserExecResult> {
    let current_url = state
        .browser
        .list_spaces()
        .await
        .ok()
        .and_then(|spaces| {
            spaces
                .into_iter()
                .find(|s| s.space_id == req.space_id)
                .map(|s| s.url)
        });

    if let Some(finding) = assess_browser_actions(&req.actions, current_url.as_deref(), None) {
        let _ = state
            .browser
            .set_space_status(&req.space_id, BrowserSpaceStatus::AwaitingApproval)
            .await;
        emit_space_snapshot(&app, &state.browser, &req.space_id).await;

        let conv_id = req.conversation_id.clone().unwrap_or_default();
        let approval = finding.into_approval_request(conv_id, Some(req.space_id.clone()));
        let (pending_req, rx) = state.approval_gate.request_approval(approval);
        let request_id = pending_req.request_id.clone();
        let _ = app.emit(EVENT_HITL_APPROVAL_REQUIRED, &pending_req);

        let decision =
            ApprovalGate::await_decision(rx, Duration::from_secs(APPROVAL_TIMEOUT_SECS)).await;
        if let Err(err) = decision {
            state.approval_gate.cancel_pending(&request_id);
            let _ = state
                .browser
                .set_space_status(&req.space_id, BrowserSpaceStatus::Idle)
                .await;
            emit_space_snapshot(&app, &state.browser, &req.space_id).await;
            return Err(err);
        }
    }

    let exec_result = state
        .browser
        .execute_compound_actions(&req.space_id, &req.actions, req.task_done_cleanup)
        .await;
    emit_space_snapshot(&app, &state.browser, &req.space_id).await;
    exec_result
}

#[tauri::command]
pub async fn resolve_approval(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    approved: bool,
    note: Option<String>,
) -> AppResult<bool> {
    let resolved = state
        .approval_gate
        .resolve_approval(&request_id, approved, note.clone())?;
    if resolved {
        let _ = app.emit(
            EVENT_HITL_APPROVAL_RESOLVED,
            HitlApprovalResolvedPayload {
                request_id,
                approved,
                note,
            },
        );
    }
    Ok(resolved)
}

#[tauri::command]
pub async fn list_pending_approvals(
    state: State<'_, AppState>,
) -> AppResult<Vec<ApprovalRequest>> {
    Ok(state.approval_gate.list_pending())
}

// --- Integration Sprint: Real SSH Channel with High-Risk HITL Guardrails ---

#[tauri::command]
pub fn list_ssh_profiles(state: State<'_, AppState>) -> AppResult<Vec<SshProfile>> {
    state.ssh.list_profiles()
}

#[tauri::command]
pub fn save_ssh_profile(
    app: AppHandle,
    state: State<'_, AppState>,
    profile: SshProfile,
) -> AppResult<SshProfile> {
    let saved = state.ssh.save_profile(&profile)?;
    let _ = app.emit(EVENT_SSH_STATUS_UPDATED, &saved);
    Ok(saved)
}

#[tauri::command]
pub fn delete_ssh_profile(state: State<'_, AppState>, profile_id: String) -> AppResult<bool> {
    state.ssh.delete_profile(&profile_id)
}

#[tauri::command]
pub async fn connect_ssh_profile(
    app: AppHandle,
    state: State<'_, AppState>,
    profile_id: String,
    read_only_mode: bool,
) -> AppResult<SshProfile> {
    match state.ssh.connect_profile(&profile_id, read_only_mode).await {
        Ok(profile) => {
            let _ = app.emit(EVENT_SSH_STATUS_UPDATED, &profile);
            Ok(profile)
        }
        Err(err) => {
            if let Ok(updated) = state.ssh.get_profile(&profile_id) {
                let _ = app.emit(EVENT_SSH_STATUS_UPDATED, &updated);
            }
            Err(err)
        }
    }
}

#[tauri::command]
pub fn disconnect_ssh_profile(
    app: AppHandle,
    state: State<'_, AppState>,
    profile_id: String,
) -> AppResult<SshProfile> {
    let profile = state.ssh.disconnect_profile(&profile_id)?;
    let _ = app.emit(EVENT_SSH_STATUS_UPDATED, &profile);
    Ok(profile)
}

#[tauri::command]
pub async fn execute_ssh_command(
    app: AppHandle,
    state: State<'_, AppState>,
    req: SshExecRequest,
) -> AppResult<SshExecResult> {
    let profile = state.ssh.get_profile(&req.profile_id)?;

    if let Some(finding) = assess_ssh_command(&profile.host, &req.command, profile.read_only_mode) {
        let conv_id = req.conversation_id.clone().unwrap_or_default();
        let approval = finding.into_approval_request(conv_id, None);
        let (pending_req, rx) = state.approval_gate.request_approval(approval);
        let request_id = pending_req.request_id.clone();
        let _ = app.emit(EVENT_HITL_APPROVAL_REQUIRED, &pending_req);

        let decision =
            ApprovalGate::await_decision(rx, Duration::from_secs(APPROVAL_TIMEOUT_SECS)).await;
        if let Err(err) = decision {
            state.approval_gate.cancel_pending(&request_id);
            return Err(err);
        }
    }

    state
        .ssh
        .execute_command(&req.profile_id, &req.command, DEFAULT_OFFLOAD_INLINE_CHARS)
        .await
}

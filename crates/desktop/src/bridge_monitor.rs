//! Tauri IPC bridge commands for Feedback, Monitor Dashboard, Code Metrics, and Milestones.

use serde_json::Value;
use tauri::{AppHandle, State};

use app::AppContext;
use app::Command;
use kernel::{AppResult, FeedbackStatus};

use crate::bridge::dispatch_tauri;

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn submit_feedback(
    app: AppHandle,
    state: State<'_, AppContext>,
    title: String,
    description: String,
    error_code: Option<String>,
    source_file: Option<String>,
    source_line: Option<u32>,
    module_path: Option<String>,
    run_id: Option<String>,
    conversation_id: Option<String>,
    tags: Option<Vec<String>>,
) -> AppResult<Value> {
    let normalized_tags = match tags {
        Some(list) => list,
        None => Vec::new(),
    };
    dispatch_tauri(
        app,
        state,
        Command::SubmitFeedback {
            title,
            description,
            error_code,
            source_file,
            source_line,
            module_path,
            run_id,
            conversation_id,
            tags: normalized_tags,
        },
    )
    .await
}

#[tauri::command]
pub async fn list_feedback(
    app: AppHandle,
    state: State<'_, AppContext>,
    status: Option<FeedbackStatus>,
    tag: Option<String>,
    limit: Option<u32>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListFeedback { status, tag, limit }).await
}

#[tauri::command]
pub async fn update_feedback_status(
    app: AppHandle,
    state: State<'_, AppContext>,
    feedback_id: String,
    status: FeedbackStatus,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::UpdateFeedbackStatus {
            feedback_id,
            status,
        },
    )
    .await
}

#[tauri::command]
pub async fn get_monitor_dashboard(
    app: AppHandle,
    state: State<'_, AppContext>,
    window_hours: Option<u32>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::GetMonitorDashboard { window_hours }).await
}

#[tauri::command]
pub async fn get_code_metrics(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::GetCodeMetrics).await
}

#[tauri::command]
pub async fn list_version_milestones(
    app: AppHandle,
    state: State<'_, AppContext>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListVersionMilestones).await
}

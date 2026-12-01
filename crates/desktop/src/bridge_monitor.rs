//! Tauri IPC bridge commands for Feedback, Monitor Dashboard, Code Metrics, and Milestones.

use tauri::State;

use app::AppContext;
use kernel::{
    AppResult, CodeMetricsSnapshot, FeedbackReport, FeedbackStatus, MonitorDashboardSnapshot,
    VersionMilestone,
};

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn submit_feedback(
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
) -> AppResult<FeedbackReport> {
    #[allow(clippy::manual_unwrap_or_default)]
    let normalized_tags = match tags {
        Some(list) => list,
        None => Vec::new(),
    };
    state.submit_feedback(
        title,
        description,
        error_code,
        source_file,
        source_line,
        module_path,
        run_id,
        conversation_id,
        normalized_tags,
    )
}

#[tauri::command]
pub fn list_feedback(
    state: State<'_, AppContext>,
    status: Option<FeedbackStatus>,
    tag: Option<String>,
    limit: Option<u32>,
) -> AppResult<Vec<FeedbackReport>> {
    state.list_feedback(status, tag.as_deref(), limit)
}

#[tauri::command]
pub fn update_feedback_status(
    state: State<'_, AppContext>,
    feedback_id: String,
    status: FeedbackStatus,
) -> AppResult<FeedbackReport> {
    state.update_feedback_status(&feedback_id, status)
}

#[tauri::command]
pub fn get_monitor_dashboard(
    state: State<'_, AppContext>,
    window_hours: Option<u32>,
) -> AppResult<MonitorDashboardSnapshot> {
    state.get_monitor_dashboard(window_hours)
}

#[tauri::command]
pub fn get_code_metrics(state: State<'_, AppContext>) -> AppResult<CodeMetricsSnapshot> {
    state.get_code_metrics()
}

#[tauri::command]
pub fn list_version_milestones(state: State<'_, AppContext>) -> AppResult<Vec<VersionMilestone>> {
    state.list_version_milestones()
}

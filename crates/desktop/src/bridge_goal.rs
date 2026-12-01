//! Goal Phase 1-3 Tauri IPC bridge commands (`crates/desktop/src/bridge_goal.rs`).
//!
//! Keeps `crates/desktop/src/bridge.rs` under the Rule 10 ceiling while maintaining
//! 1:1 parity with `Command` variants in `crates/kernel`.

use tauri::State;

use app::AppContext;
use kernel::{
    AppResult, CodeMetricsSnapshot, Conversation, FeedbackReport, FeedbackStatus,
    MonitorDashboardSnapshot, ScenarioPreset, ScheduleJob, ScheduleRunRecord, TodoItem,
    VersionMilestone, WorkTaskItem, WorkTaskStatus,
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

#[tauri::command]
pub fn save_skill_preset(
    state: State<'_, AppContext>,
    preset: ScenarioPreset,
) -> AppResult<ScenarioPreset> {
    state.save_skill_preset(preset)
}

#[tauri::command]
pub fn delete_skill_preset(state: State<'_, AppContext>, preset_id: String) -> AppResult<bool> {
    state.delete_skill_preset(&preset_id)
}

#[tauri::command]
pub fn export_skill_presets(state: State<'_, AppContext>) -> AppResult<Vec<ScenarioPreset>> {
    state.export_skill_presets()
}

#[tauri::command]
pub fn import_skill_presets(
    state: State<'_, AppContext>,
    presets: Vec<ScenarioPreset>,
) -> AppResult<Vec<ScenarioPreset>> {
    state.import_skill_presets(presets)
}

#[tauri::command]
pub fn update_conversation_tags(
    state: State<'_, AppContext>,
    conversation_id: String,
    tags: Vec<String>,
) -> AppResult<Conversation> {
    state.update_conversation_tags(&conversation_id, &tags)
}

#[tauri::command]
pub fn list_schedule_jobs(state: State<'_, AppContext>) -> AppResult<Vec<ScheduleJob>> {
    state.list_schedule_jobs()
}

#[tauri::command]
pub fn save_schedule_job(
    state: State<'_, AppContext>,
    job: ScheduleJob,
) -> AppResult<ScheduleJob> {
    state.save_schedule_job(job)
}

#[tauri::command]
pub fn delete_schedule_job(state: State<'_, AppContext>, job_id: String) -> AppResult<bool> {
    state.delete_schedule_job(&job_id)
}

#[tauri::command]
pub fn toggle_schedule_job(
    state: State<'_, AppContext>,
    job_id: String,
    enabled: bool,
) -> AppResult<ScheduleJob> {
    state.toggle_schedule_job(&job_id, enabled)
}

#[tauri::command]
pub async fn run_schedule_job_now(
    state: State<'_, AppContext>,
    job_id: String,
) -> AppResult<ScheduleRunRecord> {
    state.run_schedule_job_now(&job_id).await
}

#[tauri::command]
pub fn list_schedule_runs(
    state: State<'_, AppContext>,
    job_id: Option<String>,
    limit: Option<u32>,
) -> AppResult<Vec<ScheduleRunRecord>> {
    state.list_schedule_runs(job_id.as_deref(), limit)
}

#[tauri::command]
pub fn list_todos(
    state: State<'_, AppContext>,
    include_done: Option<bool>,
    tag: Option<String>,
) -> AppResult<Vec<TodoItem>> {
    state.list_todos(include_done.unwrap_or(true), tag.as_deref())
}

#[tauri::command]
pub fn save_todo(state: State<'_, AppContext>, todo: TodoItem) -> AppResult<TodoItem> {
    state.save_todo(todo)
}

#[tauri::command]
pub fn delete_todo(state: State<'_, AppContext>, todo_id: String) -> AppResult<bool> {
    state.delete_todo(&todo_id)
}

#[tauri::command]
pub fn list_work_tasks(
    state: State<'_, AppContext>,
    status: Option<WorkTaskStatus>,
    assigned_role: Option<String>,
    tag: Option<String>,
) -> AppResult<Vec<WorkTaskItem>> {
    state.list_work_tasks(status, assigned_role.as_deref(), tag.as_deref())
}

#[tauri::command]
pub fn save_work_task(
    state: State<'_, AppContext>,
    task: WorkTaskItem,
) -> AppResult<WorkTaskItem> {
    state.save_work_task(task)
}

#[tauri::command]
pub fn delete_work_task(state: State<'_, AppContext>, task_id: String) -> AppResult<bool> {
    state.delete_work_task(&task_id)
}

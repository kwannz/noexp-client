//! Tauri IPC bridge commands for Skills, Conversation Tags, and Schedules.

use tauri::State;

use app::AppContext;
use kernel::{AppResult, Conversation, ScenarioPreset, ScheduleJob, ScheduleRunRecord};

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

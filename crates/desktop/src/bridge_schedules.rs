//! Tauri IPC bridge commands for Skills, Conversation Tags, and Schedules.

use serde_json::Value;
use tauri::{AppHandle, State};

use app::AppContext;
use kernel::{AppResult, Command, ScenarioPreset, ScheduleJob};

use crate::bridge::dispatch_tauri;

#[tauri::command]
pub async fn save_skill_preset(
    app: AppHandle,
    state: State<'_, AppContext>,
    preset: ScenarioPreset,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SaveSkillPreset { preset }).await
}

#[tauri::command]
pub async fn delete_skill_preset(
    app: AppHandle,
    state: State<'_, AppContext>,
    preset_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DeleteSkillPreset { preset_id }).await
}

#[tauri::command]
pub async fn export_skill_presets(
    app: AppHandle,
    state: State<'_, AppContext>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ExportSkillPresets).await
}

#[tauri::command]
pub async fn import_skill_presets(
    app: AppHandle,
    state: State<'_, AppContext>,
    presets: Vec<ScenarioPreset>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ImportSkillPresets { presets }).await
}

#[tauri::command]
pub async fn update_conversation_tags(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    tags: Vec<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::UpdateConversationTags {
            conversation_id,
            tags,
        },
    )
    .await
}

#[tauri::command]
pub async fn list_schedule_jobs(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListScheduleJobs).await
}

#[tauri::command]
pub async fn save_schedule_job(
    app: AppHandle,
    state: State<'_, AppContext>,
    job: ScheduleJob,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SaveScheduleJob { job }).await
}

#[tauri::command]
pub async fn delete_schedule_job(
    app: AppHandle,
    state: State<'_, AppContext>,
    job_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DeleteScheduleJob { job_id }).await
}

#[tauri::command]
pub async fn toggle_schedule_job(
    app: AppHandle,
    state: State<'_, AppContext>,
    job_id: String,
    enabled: bool,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ToggleScheduleJob { job_id, enabled }).await
}

#[tauri::command]
pub async fn run_schedule_job_now(
    app: AppHandle,
    state: State<'_, AppContext>,
    job_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::RunScheduleJobNow { job_id }).await
}

#[tauri::command]
pub async fn list_schedule_runs(
    app: AppHandle,
    state: State<'_, AppContext>,
    job_id: Option<String>,
    limit: Option<u32>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListScheduleRuns { job_id, limit }).await
}

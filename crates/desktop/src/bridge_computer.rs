//! Native desktop IPC commands use the same typed command handlers as the rest of the shell.

use app::AppContext;
use app::Command;
use kernel::{
    AppResult, ComputerActionRequest, ComputerScreenshotRequest, ComputerSnapshotRequest,
};
use serde_json::Value;
use tauri::{AppHandle, State};

use crate::bridge::dispatch_tauri;

#[tauri::command]
pub async fn get_computer_status(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::GetComputerStatus).await
}

#[tauri::command]
pub async fn list_computer_windows(
    handle: AppHandle,
    state: State<'_, AppContext>,
    app: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(handle, state, Command::ListComputerWindows { app }).await
}

#[tauri::command]
pub async fn snapshot_computer(
    app: AppHandle,
    state: State<'_, AppContext>,
    req: ComputerSnapshotRequest,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SnapshotComputer { req }).await
}

#[tauri::command]
pub async fn execute_computer_action(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: Option<String>,
    req: ComputerActionRequest,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::ExecuteComputerAction {
            conversation_id,
            req,
        },
    )
    .await
}

#[tauri::command]
pub async fn capture_computer_screenshot(
    app: AppHandle,
    state: State<'_, AppContext>,
    req: ComputerScreenshotRequest,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::CaptureComputerScreenshot { req }).await
}

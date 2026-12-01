//! Computer Use Tauri IPC bridge commands (`crates/desktop/src/bridge_computer.rs`).
//!
//! 1:1 parity with the 5 Computer Use `Command` variants in `crates/kernel`.

use tauri::{AppHandle, State};

use app::AppContext;
use kernel::{
    AppResult, ComputerActionRequest, ComputerActionResult, ComputerScreenshotRequest,
    ComputerScreenshotResult, ComputerSnapshotRequest, ComputerSnapshotResult, ComputerStatus,
    ComputerWindowInfo,
};

#[tauri::command]
pub async fn get_computer_status(state: State<'_, AppContext>) -> AppResult<ComputerStatus> {
    state.get_computer_status().await
}

#[tauri::command]
pub async fn list_computer_windows(
    state: State<'_, AppContext>,
    app: Option<String>,
) -> AppResult<Vec<ComputerWindowInfo>> {
    state.list_computer_windows(app.as_deref()).await
}

#[tauri::command]
pub async fn snapshot_computer(
    state: State<'_, AppContext>,
    req: ComputerSnapshotRequest,
) -> AppResult<ComputerSnapshotResult> {
    state.snapshot_computer(req).await
}

#[tauri::command]
pub async fn execute_computer_action(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: Option<String>,
    req: ComputerActionRequest,
) -> AppResult<ComputerActionResult> {
    let sink = crate::bridge::make_tauri_event_sink(app);
    state
        .execute_computer_action(conversation_id.as_deref(), req, sink)
        .await
}

#[tauri::command]
pub async fn capture_computer_screenshot(
    state: State<'_, AppContext>,
    req: ComputerScreenshotRequest,
) -> AppResult<ComputerScreenshotResult> {
    state.capture_computer_screenshot(req).await
}

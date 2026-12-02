use app::AppContext;
use kernel::{AppResult};
use app::Command;
use serde_json::Value;
use tauri::{AppHandle, State};

use crate::bridge::dispatch_tauri;

#[tauri::command]
pub async fn browse_local_directories(
    app: AppHandle,
    state: State<'_, AppContext>,
    path: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::BrowseLocalDirectories { path }).await
}

#[tauri::command]
pub async fn pick_native_folder(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::PickNativeFolder).await
}

#[tauri::command]
pub async fn list_workspace_entries(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    rel_dir: Option<String>,
    committed: Option<bool>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::ListWorkspaceEntries {
            conversation_id,
            rel_dir,
            committed,
        },
    )
    .await
}

#[tauri::command]
pub async fn read_workspace_file(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    rel_path: String,
    committed: Option<bool>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::ReadWorkspaceFile {
            conversation_id,
            rel_path,
            committed,
        },
    )
    .await
}

#[tauri::command]
pub async fn write_workspace_file(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    rel_path: String,
    content: String,
    expected_revision: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::WriteWorkspaceFile {
            conversation_id,
            rel_path,
            content,
            expected_revision,
        },
    )
    .await
}

#[tauri::command]
pub async fn mutate_workspace_entry(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    op: kernel::WorkspaceEntryOp,
    rel_path: String,
    target_rel_path: Option<String>,
    confirm_recursive: Option<bool>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::MutateWorkspaceEntry {
            conversation_id,
            op,
            rel_path,
            target_rel_path,
            confirm_recursive,
        },
    )
    .await
}

#[tauri::command]
pub async fn init_workspace_git(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::InitWorkspaceGit { conversation_id }).await
}

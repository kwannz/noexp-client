//! Tauri IPC bridge commands for memory palaces: list, save, delete, mount, export, import and
//! rebuild palaces, and list, remember and delete their entries.

use serde_json::Value;
use tauri::{AppHandle, State};

use app::AppContext;
use app::Command;
use kernel::{AppResult, MemoryEntry, MemorySource, PalaceConfig};

use crate::bridge::dispatch_tauri;

#[tauri::command]
pub async fn list_palaces(app: AppHandle, state: State<'_, AppContext>) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListPalaces).await
}

#[tauri::command]
pub async fn save_palace(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace: PalaceConfig,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SavePalace { palace }).await
}

#[tauri::command]
pub async fn delete_palace(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DeletePalace { palace_id }).await
}

#[tauri::command]
pub async fn mount_palaces(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    palace_ids: Vec<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::MountPalaces {
            conversation_id,
            palace_ids,
        },
    )
    .await
}

#[tauri::command]
pub async fn list_mounted_palaces(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListMountedPalaces { conversation_id }).await
}

#[tauri::command]
pub async fn list_memories(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
    room: Option<String>,
    query: Option<String>,
    limit: Option<u32>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::ListMemories {
            palace_id,
            room,
            query,
            limit,
        },
    )
    .await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn remember_entry(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
    room: String,
    content: String,
    conversation_id: Option<String>,
    message_id: Option<String>,
    source: Option<MemorySource>,
) -> AppResult<Value> {
    let resolved_source = match source {
        Some(s) => s,
        None => MemorySource::ExplicitUser,
    };
    dispatch_tauri(
        app,
        state,
        Command::RememberEntry {
            palace_id,
            room,
            content,
            conversation_id,
            message_id,
            source: resolved_source,
        },
    )
    .await
}

#[tauri::command]
pub async fn delete_memory(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
    entry_id: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::DeleteMemory {
            palace_id,
            entry_id,
        },
    )
    .await
}

#[tauri::command]
pub async fn export_palace(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ExportPalace { palace_id }).await
}

#[tauri::command]
pub async fn import_palace(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
    entries: Vec<MemoryEntry>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ImportPalace { palace_id, entries }).await
}

#[tauri::command]
pub async fn rebuild_palace_index(
    app: AppHandle,
    state: State<'_, AppContext>,
    palace_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::RebuildPalaceIndex { palace_id }).await
}

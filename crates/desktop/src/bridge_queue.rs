//! Tauri IPC bridge commands for Card 6.4 (R6) Message Queue & Immediate Interrupt (`inject`).

use serde_json::Value;
use tauri::{AppHandle, State};

use app::AppContext;
use kernel::{AppResult, Attachment};
use app::Command;

use crate::bridge::dispatch_tauri;

#[tauri::command]
pub async fn list_queued_messages(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListQueuedMessages { conversation_id }).await
}

#[tauri::command]
pub async fn enqueue_message(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    content: String,
    attachments: Vec<Attachment>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::EnqueueMessage {
            conversation_id,
            content,
            attachments,
        },
    )
    .await
}

#[tauri::command]
pub async fn update_queued_message(
    app: AppHandle,
    state: State<'_, AppContext>,
    message_id: String,
    content: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::UpdateQueuedMessage {
            message_id,
            content,
        },
    )
    .await
}

#[tauri::command]
pub async fn delete_queued_message(
    app: AppHandle,
    state: State<'_, AppContext>,
    message_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DeleteQueuedMessage { message_id }).await
}

#[tauri::command]
pub async fn resume_message_queue(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ResumeMessageQueue { conversation_id }).await
}

#[tauri::command]
pub async fn inject_run_message(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    run_id: Option<String>,
    content: String,
    queued_message_id: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::InjectRunMessage {
            conversation_id,
            run_id,
            content,
            queued_message_id,
        },
    )
    .await
}

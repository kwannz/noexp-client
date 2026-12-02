//! Tauri IPC bridge commands for Todos and Hierarchical Work Tasks.

use serde_json::Value;
use tauri::{AppHandle, State};

use app::AppContext;
use kernel::{AppResult, TodoItem, WorkTaskItem, WorkTaskStatus};
use app::Command;

use crate::bridge::dispatch_tauri;

#[tauri::command]
pub async fn list_todos(
    app: AppHandle,
    state: State<'_, AppContext>,
    include_done: Option<bool>,
    tag: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListTodos { include_done, tag }).await
}

#[tauri::command]
pub async fn save_todo(
    app: AppHandle,
    state: State<'_, AppContext>,
    todo: TodoItem,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SaveTodo { todo }).await
}

#[tauri::command]
pub async fn delete_todo(
    app: AppHandle,
    state: State<'_, AppContext>,
    todo_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DeleteTodo { todo_id }).await
}

#[tauri::command]
pub async fn list_work_tasks(
    app: AppHandle,
    state: State<'_, AppContext>,
    status: Option<WorkTaskStatus>,
    assigned_role: Option<String>,
    tag: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::ListWorkTasks {
            status,
            assigned_role,
            tag,
        },
    )
    .await
}

#[tauri::command]
pub async fn save_work_task(
    app: AppHandle,
    state: State<'_, AppContext>,
    task: WorkTaskItem,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::SaveWorkTask { task }).await
}

#[tauri::command]
pub async fn delete_work_task(
    app: AppHandle,
    state: State<'_, AppContext>,
    task_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DeleteWorkTask { task_id }).await
}

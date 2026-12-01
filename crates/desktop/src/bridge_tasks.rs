//! Tauri IPC bridge commands for Todos and Hierarchical Work Tasks.

use tauri::State;

use app::AppContext;
use kernel::{AppResult, TodoItem, WorkTaskItem, WorkTaskStatus};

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

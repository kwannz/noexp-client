//! Round 3 v0.4.0 Tauri IPC bridge commands (`crates/desktop/src/bridge_workspace.rs`).
//!
//! 1:1 parity with the 16 Round 3 `Command` variants in `crates/kernel`.

use tauri::{AppHandle, State};

use app::AppContext;
use kernel::{
    AppResult, BackgroundTaskInfo, Conversation, ExternalCliTool, GitCheckpoint, PermissionMode,
    TerminalExecRequest, TerminalExecResult, WorkflowStage, WorkflowState, WorkspaceStatus,
};

#[tauri::command]
pub fn bind_workspace(
    state: State<'_, AppContext>,
    conversation_id: String,
    workspace_root: Option<String>,
) -> AppResult<Conversation> {
    state.bind_workspace(&conversation_id, workspace_root.as_deref())
}

#[tauri::command]
pub async fn get_workspace_status(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<WorkspaceStatus> {
    state.get_workspace_status(&conversation_id).await
}

#[tauri::command]
pub async fn create_git_worktree(
    state: State<'_, AppContext>,
    conversation_id: String,
    branch_name: String,
) -> AppResult<Conversation> {
    state.create_git_worktree(&conversation_id, &branch_name).await
}

#[tauri::command]
pub async fn get_git_diff(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<String> {
    state.get_git_diff(&conversation_id).await
}

#[tauri::command]
pub async fn create_checkpoint(
    state: State<'_, AppContext>,
    conversation_id: String,
    label: String,
) -> AppResult<GitCheckpoint> {
    state.create_checkpoint(&conversation_id, &label).await
}

#[tauri::command]
pub async fn rollback_checkpoint(
    state: State<'_, AppContext>,
    conversation_id: String,
    checkpoint_id: String,
) -> AppResult<String> {
    state
        .rollback_checkpoint(&conversation_id, &checkpoint_id)
        .await
}

#[tauri::command]
pub fn set_conversation_permission(
    state: State<'_, AppContext>,
    conversation_id: String,
    mode: PermissionMode,
) -> AppResult<Conversation> {
    state.set_conversation_permission(&conversation_id, mode)
}

#[tauri::command]
pub async fn execute_terminal_command(
    app: AppHandle,
    state: State<'_, AppContext>,
    req: TerminalExecRequest,
) -> AppResult<TerminalExecResult> {
    let sink = crate::bridge::make_tauri_event_sink(app);
    state.execute_terminal_command(req, sink).await
}

#[tauri::command]
pub async fn cancel_terminal_command(
    state: State<'_, AppContext>,
    exec_id: String,
) -> AppResult<bool> {
    state.cancel_terminal_command(&exec_id).await
}

#[tauri::command]
pub async fn probe_external_clis(
    state: State<'_, AppContext>,
) -> AppResult<Vec<ExternalCliTool>> {
    state.probe_external_clis().await
}

#[tauri::command]
pub fn get_workflow_state(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<WorkflowState> {
    state.get_workflow_state(&conversation_id)
}

#[tauri::command]
pub fn save_workflow_plan(
    ctx: State<'_, AppContext>,
    state: WorkflowState,
) -> AppResult<WorkflowState> {
    ctx.save_workflow_plan(state)
}

#[tauri::command]
pub async fn approve_workflow_plan(
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<WorkflowState> {
    state.approve_workflow_plan(&conversation_id).await
}

#[tauri::command]
pub async fn advance_workflow_stage(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    stage: WorkflowStage,
) -> AppResult<WorkflowState> {
    let sink = crate::bridge::make_tauri_event_sink(app);
    state
        .advance_workflow_stage_async(&conversation_id, stage, sink)
        .await
}

#[tauri::command]
pub fn list_background_tasks(state: State<'_, AppContext>) -> AppResult<Vec<BackgroundTaskInfo>> {
    state.list_background_tasks()
}

#[tauri::command]
pub async fn cancel_background_task(
    state: State<'_, AppContext>,
    task_id: String,
) -> AppResult<bool> {
    state.cancel_background_task(&task_id).await
}

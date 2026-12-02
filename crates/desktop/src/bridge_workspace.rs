//! Tauri IPC bridge commands for Workspace, Git, Permissions, Terminal, Workflows & Background Tasks.

use serde_json::Value;
use tauri::{AppHandle, State};

use app::AppContext;
use app::Command;
use kernel::{AppResult, PermissionMode, TerminalExecRequest, WorkflowStage, WorkflowState};

use crate::bridge::dispatch_tauri;

#[tauri::command]
pub async fn bind_workspace(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    workspace_root: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::BindWorkspace {
            conversation_id,
            workspace_root,
        },
    )
    .await
}

#[tauri::command]
pub async fn create_workspace(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    name: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::CreateWorkspace {
            conversation_id,
            name,
        },
    )
    .await
}

#[tauri::command]
pub async fn reveal_workspace(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::RevealWorkspace { conversation_id }).await
}

#[tauri::command]
pub async fn get_workspace_status(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::GetWorkspaceStatus { conversation_id }).await
}

#[tauri::command]
pub async fn create_git_worktree(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    branch_name: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::CreateGitWorktree {
            conversation_id,
            branch_name,
        },
    )
    .await
}

#[tauri::command]
pub async fn get_git_diff(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::GetGitDiff { conversation_id }).await
}

#[tauri::command]
pub async fn get_structured_diff(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    scope: Option<String>,
    checkpoint_id: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::GetStructuredDiff {
            conversation_id,
            scope,
            checkpoint_id,
        },
    )
    .await
}

#[tauri::command]
pub async fn create_checkpoint(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    label: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::CreateCheckpoint {
            conversation_id,
            label,
        },
    )
    .await
}

#[tauri::command]
pub async fn rollback_checkpoint(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    checkpoint_id: String,
    truncate_conversation: Option<bool>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::RollbackCheckpoint {
            conversation_id,
            checkpoint_id,
            truncate_conversation,
        },
    )
    .await
}

#[tauri::command]
pub async fn revert_checkpoint_file(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    checkpoint_id: String,
    file_path: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::RevertCheckpointFile {
            conversation_id,
            checkpoint_id,
            file_path,
        },
    )
    .await
}

#[tauri::command]
pub async fn set_conversation_permission(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    mode: PermissionMode,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::SetConversationPermission {
            conversation_id,
            mode,
        },
    )
    .await
}

#[tauri::command]
pub async fn execute_terminal_command(
    app: AppHandle,
    state: State<'_, AppContext>,
    req: TerminalExecRequest,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ExecuteTerminalCommand { req }).await
}

#[tauri::command]
pub async fn cancel_terminal_command(
    app: AppHandle,
    state: State<'_, AppContext>,
    exec_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::CancelTerminalCommand { exec_id }).await
}

#[tauri::command]
pub async fn get_workflow_state(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::GetWorkflowState { conversation_id }).await
}

#[tauri::command]
pub async fn save_workflow_plan(
    app: AppHandle,
    ctx: State<'_, AppContext>,
    state: WorkflowState,
) -> AppResult<Value> {
    dispatch_tauri(app, ctx, Command::SaveWorkflowPlan { state }).await
}

#[tauri::command]
pub async fn approve_workflow_plan(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ApproveWorkflowPlan { conversation_id }).await
}

#[tauri::command]
pub async fn advance_workflow_stage(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    stage: WorkflowStage,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::AdvanceWorkflowStage {
            conversation_id,
            stage,
        },
    )
    .await
}

#[tauri::command]
pub async fn list_background_tasks(
    app: AppHandle,
    state: State<'_, AppContext>,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListBackgroundTasks).await
}

#[tauri::command]
pub async fn cancel_background_task(
    app: AppHandle,
    state: State<'_, AppContext>,
    task_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::CancelBackgroundTask { task_id }).await
}

#[tauri::command]
pub async fn list_workspace_hooks(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::ListWorkspaceHooks { conversation_id }).await
}

#[tauri::command]
pub async fn approve_workspace_hooks(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    config_sha256: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::ApproveWorkspaceHooks {
            conversation_id,
            config_sha256,
        },
    )
    .await
}

#[tauri::command]
pub async fn generate_commit_message(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    files: Vec<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::GenerateCommitMessage {
            conversation_id,
            files,
        },
    )
    .await
}

#[tauri::command]
pub async fn generate_branch_name(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: Option<String>,
    user_message: String,
    naming_mode: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::GenerateBranchName {
            conversation_id,
            user_message,
            naming_mode,
        },
    )
    .await
}

#[tauri::command]
pub async fn commit_workspace_changes(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    subject: String,
    body: String,
    files: Vec<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::CommitWorkspaceChanges {
            conversation_id,
            subject,
            body,
            files,
        },
    )
    .await
}

#[tauri::command]
pub async fn push_workspace_branch(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    remote: Option<String>,
    branch: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::PushWorkspaceBranch {
            conversation_id,
            remote,
            branch,
        },
    )
    .await
}

#[tauri::command]
pub async fn start_prompt_fanout(
    app: AppHandle,
    state: State<'_, AppContext>,
    conversation_id: String,
    prompt: String,
    targets: Vec<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::StartPromptFanout {
            conversation_id,
            prompt,
            targets,
        },
    )
    .await
}

#[tauri::command]
pub async fn get_fanout_session(
    app: AppHandle,
    state: State<'_, AppContext>,
    session_id: Option<String>,
    conversation_id: Option<String>,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::GetFanoutSession {
            session_id,
            conversation_id,
        },
    )
    .await
}

#[tauri::command]
pub async fn merge_fanout_branch(
    app: AppHandle,
    state: State<'_, AppContext>,
    session_id: String,
    branch_id: String,
) -> AppResult<Value> {
    dispatch_tauri(
        app,
        state,
        Command::MergeFanoutBranch {
            session_id,
            branch_id,
        },
    )
    .await
}

#[tauri::command]
pub async fn discard_fanout(
    app: AppHandle,
    state: State<'_, AppContext>,
    session_id: String,
) -> AppResult<Value> {
    dispatch_tauri(app, state, Command::DiscardFanout { session_id }).await
}

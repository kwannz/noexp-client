//! Round 3 v0.4.0 command dispatch:
//! Project Workspace / Git Worktree / Checkpoints, Per-Conversation Permission Modes,
//! Managed Local Terminal, External CLI Probes, Plan-First Workflows, and Background Tasks.

use serde_json::Value;

use kernel::{
    AppError, AppResult, BackgroundTaskInfo, Command, Conversation, ExternalCliTool, GitCheckpoint,
    PermissionMode, TerminalExecRequest, TerminalExecResult, WorkflowStage, WorkflowState,
    WorkspaceStatus,
};

use crate::wiring::AppContext;

impl AppContext {
    pub async fn try_dispatch_workspace(&self, cmd: Command) -> Result<AppResult<Value>, Command> {
        match cmd {
            Command::BindWorkspace {
                conversation_id,
                workspace_root,
            } => Ok(self
                .bind_workspace(&conversation_id, workspace_root.as_deref())
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::GetWorkspaceStatus { conversation_id } => Ok(self
                .get_workspace_status(&conversation_id)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::CreateGitWorktree {
                conversation_id,
                branch_name,
            } => Ok(self
                .create_git_worktree(&conversation_id, &branch_name)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::GetGitDiff { conversation_id } => Ok(self
                .get_git_diff(&conversation_id)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::CreateCheckpoint {
                conversation_id,
                label,
            } => Ok(self
                .create_checkpoint(&conversation_id, &label)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::RollbackCheckpoint {
                conversation_id,
                checkpoint_id,
            } => Ok(self
                .rollback_checkpoint(&conversation_id, &checkpoint_id)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::SetConversationPermission {
                conversation_id,
                mode,
            } => Ok(self
                .set_conversation_permission(&conversation_id, mode)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ExecuteTerminalCommand { req } => Ok(self
                .execute_terminal_command(req)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::CancelTerminalCommand { exec_id } => Ok(self
                .cancel_terminal_command(&exec_id)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ProbeExternalClis => Ok(self
                .probe_external_clis()
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::GetWorkflowState { conversation_id } => Ok(self
                .get_workflow_state(&conversation_id)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::SaveWorkflowPlan { state } => Ok(self
                .save_workflow_plan(state)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ApproveWorkflowPlan { conversation_id } => Ok(self
                .approve_workflow_plan(&conversation_id)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::AdvanceWorkflowStage {
                conversation_id,
                stage,
            } => Ok(self
                .advance_workflow_stage(&conversation_id, stage)
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::ListBackgroundTasks => Ok(self
                .list_background_tasks()
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            Command::CancelBackgroundTask { task_id } => Ok(self
                .cancel_background_task(&task_id)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?))),
            other => Err(other),
        }
    }

    pub fn bind_workspace(
        &self,
        conversation_id: &str,
        workspace_root: Option<&str>,
    ) -> AppResult<Conversation> {
        let normalized = workspace_root.map(str::trim).filter(|s| !s.is_empty());
        if let Some(path) = normalized {
            let p = std::path::Path::new(path);
            if !p.exists() || !p.is_dir() {
                return Err(AppError::InvalidInput(format!(
                    "Workspace path does not exist or is not a directory: {path}"
                )));
            }
        }
        let updated = self
            .store
            .update_conversation_workspace(conversation_id, normalized, None, None)?;
        tracing::info!(
            module = "WKS",
            code = "WKS-001",
            conversation_id,
            workspace_root = updated.workspace_root.as_deref().unwrap_or(""),
            "Updated conversation workspace binding"
        );
        Ok(updated)
    }

    pub async fn get_workspace_status(&self, conversation_id: &str) -> AppResult<WorkspaceStatus> {
        let conv = self.store.get_conversation(conversation_id)?;
        let checkpoints = self.store.list_git_checkpoints(conversation_id)?;
        let Some(root_path) = conv.workspace_root else {
            return Ok(WorkspaceStatus {
                root_path: String::new(),
                worktree_path: None,
                branch: None,
                is_git_repo: false,
                dirty_count: 0,
                changed_files: Vec::new(),
                context_files: Vec::new(),
                checkpoints,
            });
        };
        let active_dir = conv.worktree_path.as_deref().unwrap_or(&root_path);
        let active_path = std::path::Path::new(active_dir);
        let is_git_repo = active_path.join(".git").exists();
        let mut context_files = Vec::new();
        for name in ["CLAUDE.md", "AGENTS.md", "README.md"] {
            if active_path.join(name).is_file() {
                context_files.push(name.to_string());
            }
        }
        Ok(WorkspaceStatus {
            root_path,
            worktree_path: conv.worktree_path,
            branch: conv.worktree_branch,
            is_git_repo,
            dirty_count: 0,
            changed_files: Vec::new(),
            context_files,
            checkpoints,
        })
    }

    pub async fn create_git_worktree(
        &self,
        conversation_id: &str,
        branch_name: &str,
    ) -> AppResult<Conversation> {
        let _conv = self.store.get_conversation(conversation_id)?;
        if branch_name.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Branch name cannot be empty".to_string(),
            ));
        }
        Err(AppError::InvalidInput(
            "Git worktree driver is not attached yet (scheduled for Phase 1B WorkspaceHost wiring)"
                .to_string(),
        ))
    }

    pub async fn get_git_diff(&self, conversation_id: &str) -> AppResult<String> {
        let conv = self.store.get_conversation(conversation_id)?;
        if conv.workspace_root.is_none() {
            return Err(AppError::InvalidInput(
                "No workspace bound to this conversation".to_string(),
            ));
        }
        Ok(String::new())
    }

    pub async fn create_checkpoint(
        &self,
        conversation_id: &str,
        label: &str,
    ) -> AppResult<GitCheckpoint> {
        let conv = self.store.get_conversation(conversation_id)?;
        if conv.workspace_root.is_none() {
            return Err(AppError::InvalidInput(
                "Bind a workspace before creating a checkpoint".to_string(),
            ));
        }
        self.store.save_git_checkpoint(&GitCheckpoint {
            id: String::new(),
            conversation_id: conversation_id.to_string(),
            label: label.to_string(),
            snapshot_ref: "HEAD".to_string(),
            files_changed: 0,
            created_at: String::new(),
        })
    }

    pub async fn rollback_checkpoint(
        &self,
        conversation_id: &str,
        checkpoint_id: &str,
    ) -> AppResult<String> {
        let checkpoints = self.store.list_git_checkpoints(conversation_id)?;
        let cp = checkpoints
            .into_iter()
            .find(|c| c.id == checkpoint_id)
            .ok_or_else(|| AppError::NotFound(format!("Checkpoint not found: {checkpoint_id}")))?;
        Ok(format!(
            "Checkpoint '{}' ({}) verified; git rollback activates with WorkspaceHost in Phase 1B",
            cp.label, cp.snapshot_ref
        ))
    }

    pub fn set_conversation_permission(
        &self,
        conversation_id: &str,
        mode: PermissionMode,
    ) -> AppResult<Conversation> {
        let updated = self
            .store
            .update_conversation_permission(conversation_id, mode)?;
        tracing::info!(
            module = "PRM",
            code = "PRM-001",
            conversation_id,
            mode = ?mode,
            "Updated conversation permission mode"
        );
        Ok(updated)
    }

    pub async fn execute_terminal_command(
        &self,
        req: TerminalExecRequest,
    ) -> AppResult<TerminalExecResult> {
        if req.command.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Terminal command cannot be empty".to_string(),
            ));
        }
        Err(AppError::InvalidInput(
            "Managed local terminal driver is not attached yet (scheduled for Phase 1B WorkspaceHost wiring)"
                .to_string(),
        ))
    }

    pub async fn cancel_terminal_command(&self, _exec_id: &str) -> AppResult<bool> {
        Ok(false)
    }

    pub async fn probe_external_clis(&self) -> AppResult<Vec<ExternalCliTool>> {
        Ok(Vec::new())
    }

    pub fn get_workflow_state(&self, conversation_id: &str) -> AppResult<WorkflowState> {
        let _conv = self.store.get_conversation(conversation_id)?;
        match self.store.get_workflow_state(conversation_id)? {
            Some(state) => Ok(state),
            None => Ok(WorkflowState {
                conversation_id: conversation_id.to_string(),
                stage: WorkflowStage::Plan,
                summary: String::new(),
                steps: Vec::new(),
                grounding_warnings: Vec::new(),
                read_files: Vec::new(),
                verified_commands: Vec::new(),
                updated_at: String::new(),
            }),
        }
    }

    pub fn save_workflow_plan(&self, mut state: WorkflowState) -> AppResult<WorkflowState> {
        let _conv = self.store.get_conversation(&state.conversation_id)?;
        if state.stage == WorkflowStage::Plan && !state.steps.is_empty() {
            state.stage = WorkflowStage::AwaitingApproval;
        }
        self.store.save_workflow_state(&state)
    }

    pub async fn approve_workflow_plan(&self, conversation_id: &str) -> AppResult<WorkflowState> {
        let mut state = self.get_workflow_state(conversation_id)?;
        state.stage = WorkflowStage::Execute;
        self.store.save_workflow_state(&state)
    }

    pub fn advance_workflow_stage(
        &self,
        conversation_id: &str,
        stage: WorkflowStage,
    ) -> AppResult<WorkflowState> {
        let mut state = self.get_workflow_state(conversation_id)?;
        state.stage = stage;
        self.store.save_workflow_state(&state)
    }

    pub fn list_background_tasks(&self) -> AppResult<Vec<BackgroundTaskInfo>> {
        Ok(Vec::new())
    }

    pub async fn cancel_background_task(&self, _task_id: &str) -> AppResult<bool> {
        Ok(false)
    }
}

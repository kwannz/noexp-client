//! 职责：把真实工作区、Git 和终端驱动接入公共端口。
//! 边界与依赖：仅向 kernel 暴露能力，不跨驱动复制实现。
//! 核心不变量：终端命令和交互会话共用同一管理器。
//! Unified `LocalWorkspaceHost` implementing `kernel::WorkspaceHost`
//! (`crates/drivers/src/workspace_git/host.rs`).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use kernel::{
    AppResult, GitCheckpoint, SandboxAvailability, StructuredDiff, TerminalExecRequest,
    TerminalExecResult, TerminalSandboxPolicy, WorkspaceHost, WorkspaceStatus,
    WorktreeMergeOutcome,
};

use crate::terminal::{probe_sandbox_availability, ManagedTerminal};
use crate::workspace_git;

/// Production `WorkspaceHost` backed by `ManagedTerminal` and `workspace_git`.
#[derive(Debug, Clone, Default)]
pub struct LocalWorkspaceHost {
    terminal: ManagedTerminal,
}

impl LocalWorkspaceHost {
    pub fn new() -> Self {
        Self {
            terminal: ManagedTerminal::new(),
        }
    }

    pub fn with_data_dir(data_dir: PathBuf) -> Self {
        Self {
            terminal: ManagedTerminal::with_data_dir(data_dir),
        }
    }

    // integration-test-hook: crates/drivers/tests/workspace_host_tests.rs
    pub fn with_terminal_limits(default_timeout: Duration, max_capture_bytes: usize) -> Self {
        Self {
            terminal: ManagedTerminal::with_limits(default_timeout, max_capture_bytes),
        }
    }

    pub fn terminal(&self) -> &ManagedTerminal {
        &self.terminal
    }
}

#[async_trait]
impl WorkspaceHost for LocalWorkspaceHost {
    async fn is_git_worktree(&self, root: &str) -> AppResult<bool> {
        let dir = workspace_git::require_existing_dir(root, "Workspace root")?;
        let (code, inside, _) =
            workspace_git::run_git(&dir, &["rev-parse", "--is-inside-work-tree"]).await?;
        Ok(code == 0 && inside.trim() == "true")
    }

    async fn reveal_directory(&self, directory: &str) -> AppResult<()> {
        crate::open::open_directory(directory).await
    }

    async fn pick_native_folder(&self) -> AppResult<Option<String>> {
        workspace_git::folder_picker::pick().await
    }

    async fn init_git(&self, root: &str, directory: std::fs::File) -> AppResult<()> {
        let dir = workspace_git::require_existing_dir(root, "Workspace root")?;
        let (code, _, stderr) =
            workspace_git::run_git_at(&dir, Some(directory), &["init"], &[]).await?;
        if code != 0 {
            return Err(kernel::AppError::coded(
                "GIT-024",
                kernel::ErrorClass::UserFixable,
                format!("git init failed: {}", stderr.trim()),
            ));
        }
        Ok(())
    }

    async fn inspect_workspace(
        &self,
        root_path: &str,
        worktree_path: Option<&str>,
    ) -> AppResult<WorkspaceStatus> {
        workspace_git::inspect_workspace(root_path, worktree_path).await
    }

    async fn create_worktree(
        &self,
        root_path: &str,
        branch_name: &str,
    ) -> AppResult<(String, String)> {
        workspace_git::create_worktree(root_path, branch_name).await
    }

    async fn create_worktree_in(
        &self,
        root_path: &str,
        branch_name: &str,
        parent_dir: Option<&str>,
        base_ref: Option<&str>,
    ) -> AppResult<(String, String)> {
        workspace_git::create_worktree_in(root_path, branch_name, parent_dir, base_ref).await
    }

    async fn remove_worktree(
        &self,
        root_path: &str,
        worktree_path: &str,
        branch_name: Option<&str>,
    ) -> AppResult<()> {
        workspace_git::remove_worktree(root_path, worktree_path, branch_name).await
    }

    async fn merge_worktree_branch(
        &self,
        root_path: &str,
        branch_name: &str,
    ) -> AppResult<WorktreeMergeOutcome> {
        workspace_git::merge_worktree_branch(root_path, branch_name).await
    }

    async fn list_committed_entries(
        &self,
        cwd: &str,
        rel_dir: &str,
    ) -> AppResult<Vec<kernel::WorkspaceFileEntry>> {
        workspace_git::snapshot::list_entries(cwd, rel_dir).await
    }

    async fn read_committed_file(
        &self,
        cwd: &str,
        rel_path: &str,
        max_bytes: u64,
    ) -> AppResult<(String, u64, Option<Vec<u8>>)> {
        workspace_git::snapshot::read_file(cwd, rel_path, max_bytes).await
    }

    async fn git_diff(&self, cwd: &str) -> AppResult<String> {
        workspace_git::git_diff(cwd).await
    }

    async fn structured_diff(
        &self,
        cwd: &str,
        from_ref: Option<&str>,
        to_ref: Option<&str>,
        scope: &str,
    ) -> AppResult<StructuredDiff> {
        workspace_git::structured_diff(cwd, from_ref, to_ref, scope).await
    }

    async fn git_diff_range(
        &self,
        cwd: &str,
        base_ref: &str,
        head_ref: Option<&str>,
    ) -> AppResult<(String, Vec<String>)> {
        workspace_git::git_diff_range(cwd, base_ref, head_ref).await
    }

    async fn list_worktrees_and_branches(
        &self,
        root_path: &str,
        branch_prefix: &str,
    ) -> AppResult<(Vec<String>, Vec<String>)> {
        workspace_git::list_worktrees_and_branches(root_path, branch_prefix).await
    }

    async fn create_checkpoint(
        &self,
        conversation_id: &str,
        cwd: &str,
        label: &str,
    ) -> AppResult<GitCheckpoint> {
        workspace_git::create_checkpoint(conversation_id, cwd, label).await
    }

    async fn create_turn_checkpoint(
        &self,
        conversation_id: &str,
        cwd: &str,
        turn_idx: u32,
        label: &str,
    ) -> AppResult<GitCheckpoint> {
        workspace_git::create_turn_checkpoint(conversation_id, cwd, turn_idx, label).await
    }

    async fn rollback_checkpoint(&self, cwd: &str, snapshot_ref: &str) -> AppResult<String> {
        workspace_git::rollback_checkpoint(cwd, snapshot_ref).await
    }

    async fn revert_file_to_checkpoint(
        &self,
        cwd: &str,
        snapshot_ref: &str,
        file_path: &str,
    ) -> AppResult<String> {
        workspace_git::revert_file_to_checkpoint(cwd, snapshot_ref, file_path).await
    }

    async fn delete_conversation_checkpoints(
        &self,
        cwd: &str,
        conversation_id: &str,
    ) -> AppResult<u32> {
        workspace_git::delete_conversation_checkpoints(cwd, conversation_id).await
    }

    async fn git_commit(&self, cwd: &str, message: &str, files: &[String]) -> AppResult<String> {
        workspace_git::git_commit(cwd, message, files).await
    }

    async fn git_push(
        &self,
        cwd: &str,
        remote: Option<&str>,
        branch: Option<&str>,
    ) -> AppResult<String> {
        workspace_git::git_push(cwd, remote, branch).await
    }

    async fn exec_terminal(
        &self,
        req: &TerminalExecRequest,
        on_chunk: Option<Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>>,
    ) -> AppResult<TerminalExecResult> {
        self.terminal.exec(req, on_chunk).await
    }

    fn sandbox_availability(&self) -> SandboxAvailability {
        probe_sandbox_availability()
    }

    async fn exec_terminal_with_policy(
        &self,
        req: &TerminalExecRequest,
        policy: &TerminalSandboxPolicy,
        on_chunk: Option<Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>>,
    ) -> AppResult<TerminalExecResult> {
        self.terminal.exec_with_policy(req, policy, on_chunk).await
    }

    async fn cancel_terminal(&self, exec_id: &str) -> AppResult<bool> {
        Ok(self.terminal.cancel(exec_id))
    }

    async fn exec_pty(
        &self,
        req: &TerminalExecRequest,
        policy: &TerminalSandboxPolicy,
        size: kernel::TerminalSize,
        on_chunk: Option<Arc<dyn for<'a, 'b> Fn(&'a str, &'b str) + Send + Sync>>,
    ) -> AppResult<TerminalExecResult> {
        self.terminal.exec_pty(req, policy, size, on_chunk).await
    }
    fn terminal_sessions(&self) -> Vec<kernel::TerminalSessionInfo> {
        self.terminal.pty_sessions()
    }
    async fn write_terminal(&self, id: &str, input: &str) -> AppResult<()> {
        self.terminal.write_pty(id, input).await
    }
    fn resize_terminal(&self, id: &str, size: kernel::TerminalSize) -> AppResult<()> {
        self.terminal.resize_pty(id, size)
    }
    fn detach_terminal(&self, id: &str) -> AppResult<kernel::TerminalSessionInfo> {
        self.terminal.detach_pty(id)
    }
    fn signal_terminal(&self, id: &str, signal: kernel::TerminalSignal) -> AppResult<()> {
        self.terminal.signal_pty(id, signal)
    }
    fn shutdown_terminals(&self) {
        self.terminal.shutdown_pty();
    }
}

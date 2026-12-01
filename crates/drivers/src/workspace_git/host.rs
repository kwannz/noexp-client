//! Unified `LocalWorkspaceHost` implementing all 8 methods of `kernel::WorkspaceHost`
//! (`crates/drivers/src/workspace_git/host.rs`).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use kernel::{
    AppResult, ExternalCliTool, GitCheckpoint, SandboxAvailability, TerminalExecRequest,
    TerminalExecResult, TerminalSandboxPolicy, WorkspaceHost, WorkspaceStatus,
};

use crate::cli_agents;
use crate::terminal::{probe_sandbox_availability, ManagedTerminal};
use crate::workspace_git;

/// Production `WorkspaceHost` backed by `ManagedTerminal`, `workspace_git`, and `cli_agents`.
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

    async fn git_diff(&self, cwd: &str) -> AppResult<String> {
        workspace_git::git_diff(cwd).await
    }

    async fn create_checkpoint(
        &self,
        conversation_id: &str,
        cwd: &str,
        label: &str,
    ) -> AppResult<GitCheckpoint> {
        workspace_git::create_checkpoint(conversation_id, cwd, label).await
    }

    async fn rollback_checkpoint(&self, cwd: &str, snapshot_ref: &str) -> AppResult<String> {
        workspace_git::rollback_checkpoint(cwd, snapshot_ref).await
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

    async fn probe_cli_agents(&self) -> AppResult<Vec<ExternalCliTool>> {
        cli_agents::probe_cli_agents().await
    }
}

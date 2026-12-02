use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceEntryOp {
    CreateFile,
    CreateDir,
    Rename,
    Delete,
}

/// One entry of a workspace folder listing; the `WorkspaceHost` port returns it for committed snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceFileEntry {
    pub name: String,
    pub rel_path: String,
    pub is_dir: bool,
    #[ts(type = "number")]
    pub size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub git_status: Option<String>,
}

/// A step of the startup cleanup of a leftover sub-run worktree that can fail (INFRA-07-WT);
/// the app names each one in the user's language (INFRA-07b).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum WorktreeCleanupStep {
    /// Reading `<data_dir>/worktrees`.
    Scan,
    /// `git worktree remove --force`.
    WorktreeRemove,
    /// `git worktree prune`.
    WorktreePrune,
    /// `git show-ref` for the worktree's branch.
    BranchLookup,
    /// `git branch -D`.
    BranchDelete,
    /// Deleting the leftover directory.
    DirectoryRemove,
}

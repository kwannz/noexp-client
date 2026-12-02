//! INFRA-07b: what the startup orphan worktree cleanup could not remove, kept for the app to show.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::wiring::AppContext;

/// One failed step of the startup cleanup of a leftover sub-run worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StartupCleanupFailure {
    /// The leftover worktree directory under `<data_dir>/worktrees`.
    pub path: String,
    /// `scan`, `worktree remove`, `worktree prune`, `branch lookup`, `branch delete` or
    /// `directory remove`.
    pub step: String,
    /// Git's or the file system's error.
    pub detail: String,
}

impl From<&drivers::OrphanCleanupFailure> for StartupCleanupFailure {
    fn from(failure: &drivers::OrphanCleanupFailure) -> Self {
        Self {
            path: failure.path.display().to_string(),
            step: failure.step.to_string(),
            detail: failure.detail.clone(),
        }
    }
}

impl AppContext {
    /// The failed steps of this process's startup worktree cleanup; empty when it all succeeded.
    pub fn list_startup_cleanup_failures(&self) -> Vec<StartupCleanupFailure> {
        self.startup_cleanup_failures.as_ref().clone()
    }
}

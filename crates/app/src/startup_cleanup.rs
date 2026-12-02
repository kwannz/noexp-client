//! INFRA-07b: what the startup orphan worktree cleanup could not remove, kept for the app to show.

use kernel::WorktreeCleanupStep;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::wiring::AppContext;

/// One failed step of the startup cleanup of a leftover sub-run worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StartupCleanupFailure {
    /// The leftover worktree directory under `<data_dir>/worktrees`.
    pub path: String,
    /// The step that failed; the app names it in the user's language.
    pub step: WorktreeCleanupStep,
    /// Git's or the file system's error.
    pub detail: String,
    /// The repository the leftover belongs to, where the user runs the removal commands.
    pub repository: Option<String>,
    /// The leftover's branch, for `git branch -D <branch>`.
    pub branch: Option<String>,
    /// False when nothing under the data directory points to this leftover any more, so the next
    /// start will not report it again.
    pub checked_again_at_next_start: bool,
}

impl From<&drivers::OrphanCleanupFailure> for StartupCleanupFailure {
    fn from(failure: &drivers::OrphanCleanupFailure) -> Self {
        Self {
            path: failure.path.display().to_string(),
            step: failure.step,
            detail: failure.detail.clone(),
            repository: failure
                .repository
                .as_ref()
                .map(|repo| repo.display().to_string()),
            branch: failure.branch.clone(),
            checked_again_at_next_start: failure.checked_again_at_next_start,
        }
    }
}

impl AppContext {
    /// The failed steps of this process's startup worktree cleanup; empty when it all succeeded.
    pub fn list_startup_cleanup_failures(&self) -> Vec<StartupCleanupFailure> {
        self.startup_cleanup_failures.as_ref().clone()
    }
}

//! 职责：管理孤儿 Git 工作树后台异步清理与失败回执（`INFRA-07b`），避免冷启动阻塞于 `git`。
//! 边界与依赖：位于 `crates/app`，委托 `drivers::cleanup_orphaned_worktrees_sync`，供桌面与服务壳层共享。
//! 核心不变量/约束：空 `worktrees/` 零线程快速短路；非空目录经 `OnceLock` 保证后台与前台查询单次无竞态收敛。

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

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
    fn from(f: &drivers::OrphanCleanupFailure) -> Self {
        Self {
            path: f.path.display().to_string(),
            step: f.step,
            detail: f.detail.clone(),
            repository: f.repository.as_ref().map(|r| r.display().to_string()),
            branch: f.branch.clone(),
            checked_again_at_next_start: f.checked_again_at_next_start,
        }
    }
}

pub(crate) struct StartupCleanupHandle {
    data_dir: PathBuf,
    failures: OnceLock<Vec<StartupCleanupFailure>>,
}

fn run_orphan_cleanup(data_dir: &Path) -> Vec<StartupCleanupFailure> {
    let report = drivers::cleanup_orphaned_worktrees_sync(data_dir);
    if report.cleaned > 0 {
        tracing::info!(
            code = "WKS-040",
            cleaned_orphans = report.cleaned,
            data_dir = %data_dir.display(),
            "Cleaned orphaned sub-run worktrees during background startup recovery"
        );
    }
    for f in &report.failures {
        tracing::warn!(
            code = "WKS-040", worktree = %f.path.display(), step = ?f.step,
            repository = ?f.repository, branch = ?f.branch, error = %f.detail,
            "Startup orphan worktree cleanup incomplete; the leftover stays until removed"
        );
    }
    report.failures.iter().map(Into::into).collect()
}

impl StartupCleanupHandle {
    pub(crate) fn new(data_dir: PathBuf) -> Arc<Self> {
        let failures = OnceLock::new();
        let has_entries = std::fs::read_dir(data_dir.join("worktrees"))
            .ok()
            .is_some_and(|mut it| it.next().is_some());
        if !has_entries {
            let _already_empty = failures.set(Vec::new());
        }
        Arc::new(Self { data_dir, failures })
    }

    pub(crate) fn spawn_background(self: &Arc<Self>) {
        if self.failures.get().is_some() {
            return;
        }
        let handle = Arc::clone(self);
        if std::thread::Builder::new()
            .name("noexp-wt-cleanup".into())
            .spawn(move || {
                let _resolved = handle
                    .failures
                    .get_or_init(|| run_orphan_cleanup(&handle.data_dir));
            })
            .is_err()
        {
            let _resolved = self
                .failures
                .get_or_init(|| run_orphan_cleanup(&self.data_dir));
        }
    }

    pub(crate) fn failures(&self) -> Vec<StartupCleanupFailure> {
        self.failures
            .get_or_init(|| run_orphan_cleanup(&self.data_dir))
            .clone()
    }
}

impl AppContext {
    /// Starts orphan worktree cleanup asynchronously in the background without blocking startup.
    pub fn spawn_startup_cleanup(&self) {
        self.startup_cleanup.spawn_background();
    }

    /// The failed steps of this process's startup worktree cleanup; empty when it all succeeded.
    pub fn list_startup_cleanup_failures(&self) -> Vec<StartupCleanupFailure> {
        self.startup_cleanup.failures()
    }
}

//! 职责：工作区文件树浏览、文本读写、目录变更与已提交快照读取（`dispatch_files.rs`）。
//! 边界与依赖：归属 `crates/app`，通过 `core::guard::workspace_files` 实施路径沙箱与写锁，经 `WorkspaceHost` 读取 Git 脏状态。
//! 核心不变量/约束：所有写操作持工作区互斥锁并立即失效脏状态缓存；连续目录展开复用 2 秒 TTL 脏状态快照避免重复 `git status`。

use crate::local_folders::has_git_marker;
use crate::AppContext;
use core::guard::mode_policy::{require_mode_capability, ModeCapability};
use core::guard::workspace_files::WorkspaceFileContent;
use core::guard::workspace_files::{
    protected, snapshot_path, text_content, workspace_write_lock_key, WorkspaceDirectory,
    MAX_WORKSPACE_READ_BYTES,
};
use kernel::WorkspaceFileEntry;
use kernel::{
    AppError, AppResult, Conversation, ErrorClass, EventSink, WorkspaceEntryOp, WorkspaceStatus,
};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::OwnedMutexGuard;

const DIRTY_CACHE_TTL: Duration = Duration::from_millis(2_000);
type DirtySnapshot = Option<Arc<Vec<String>>>;

#[derive(Default)]
pub(crate) struct WorkspaceDirtyCache(Mutex<HashMap<String, (Instant, DirtySnapshot)>>);

impl WorkspaceDirtyCache {
    fn get(&self, root: &str) -> Option<DirtySnapshot> {
        let g = self.0.lock().ok()?;
        let (ts, ref snap) = *g.get(root)?;
        (ts.elapsed() < DIRTY_CACHE_TTL).then(|| snap.clone())
    }

    fn put(&self, root: &str, snap: DirtySnapshot) {
        if let Ok(mut g) = self.0.lock() {
            g.insert(root.to_owned(), (Instant::now(), snap));
        }
    }

    pub(crate) fn invalidate(&self, root: &str) {
        if let Ok(mut g) = self.0.lock() {
            g.remove(root);
        }
    }
}

async fn file_io<T: Send + 'static>(
    op: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tokio::task::spawn_blocking(op)
        .await
        .map_err(|err| AppError::Internal(format!("Workspace file task failed: {err}")))?
}

impl AppContext {
    fn editor_folder(conversation: &Conversation) -> AppResult<(String, WorkspaceDirectory)> {
        let root = Self::active_workspace_dir(conversation)?;
        let directory =
            WorkspaceDirectory::open(Path::new(&root), conversation.worktree_path.is_some())?;
        Ok((root, directory))
    }

    async fn writable_folder(
        &self,
        id: &str,
        sink: &dyn EventSink,
    ) -> AppResult<(String, WorkspaceDirectory, OwnedMutexGuard<()>)> {
        let conversation = self.store.get_conversation(id)?;
        if conversation.workspace_root.is_none() {
            require_mode_capability(conversation.permission_mode, ModeCapability::FileWrite)?;
            self.ensure_workspace(conversation, None, sink).await?;
        }
        let (conversation, _, lock) = self.lock_bound_folder_for_write(id).await?;
        let (root, directory) = Self::editor_folder(&conversation)?;
        Ok((root, directory, lock))
    }

    /// The single write gate for anything that rewrites files in a bound folder (editor saves,
    /// rollback, single-file revert): Plan is refused, and the caller holds the same per-folder
    /// write lock the agent's file tools take, re-checked after the wait.
    pub(crate) async fn lock_bound_folder_for_write(
        &self,
        id: &str,
    ) -> AppResult<(Conversation, String, OwnedMutexGuard<()>)> {
        let conversation = self.store.get_conversation(id)?;
        require_mode_capability(conversation.permission_mode, ModeCapability::FileWrite)?;
        let key = Self::active_workspace_dir(&conversation)?;
        let lock = self
            .workspace_write_locks
            .lock_key(&workspace_write_lock_key(&key))
            .await;
        let conversation = self.store.get_conversation(id)?;
        require_mode_capability(conversation.permission_mode, ModeCapability::FileWrite)?;
        if Self::active_workspace_dir(&conversation)? != key {
            return Err(AppError::coded(
                "WKS-033",
                ErrorClass::UserFixable,
                "The bound workspace changed while this action was waiting",
            ));
        }
        Ok((conversation, key, lock))
    }

    pub(crate) async fn read_workspace_file(
        &self,
        id: &str,
        raw: &str,
        sink: &dyn EventSink,
    ) -> AppResult<WorkspaceFileContent> {
        let (_, root) = Self::editor_folder(
            &self
                .ensure_workspace(self.store.get_conversation(id)?, None, sink)
                .await?,
        )?;
        let file = root.file(raw)?;
        file_io(move || file.read()).await
    }

    pub(crate) async fn write_workspace_file(
        &self,
        id: &str,
        raw: &str,
        content: String,
        revision: Option<&str>,
        sink: &dyn EventSink,
    ) -> AppResult<WorkspaceFileContent> {
        let (root_key, root, lock) = self.writable_folder(id, sink).await?;
        let file = root.file(raw)?;
        let revision = revision.map(str::to_owned);
        let saved = file_io(move || {
            let _lease = lock;
            file.save(content, revision.as_deref())
        })
        .await?;
        self.workspace_dirty_cache.invalidate(&root_key);
        Ok(saved)
    }

    pub(crate) async fn mutate_workspace_entry(
        &self,
        id: &str,
        op: WorkspaceEntryOp,
        raw: &str,
        target: Option<&str>,
        recursive: bool,
        sink: &dyn EventSink,
    ) -> AppResult<bool> {
        let (root_key, root, lock) = self.writable_folder(id, sink).await?;
        let (path, target) = (raw.to_owned(), target.map(str::to_owned));
        let mutated = file_io(move || {
            let _lease = lock;
            root.mutate(op, &path, target.as_deref(), recursive)
        })
        .await?;
        self.workspace_dirty_cache.invalidate(&root_key);
        Ok(mutated)
    }

    pub(crate) async fn list_workspace_entries(
        &self,
        id: &str,
        raw: Option<&str>,
        sink: &dyn EventSink,
    ) -> AppResult<Vec<WorkspaceFileEntry>> {
        let (root, directory) = Self::editor_folder(
            &self
                .ensure_workspace(self.store.get_conversation(id)?, None, sink)
                .await?,
        )?;
        let path = raw.map(str::to_owned);
        let changed = match self.workspace_dirty_cache.get(&root) {
            Some(Some(files)) => files,
            Some(None) => Arc::new(Vec::new()),
            None => {
                let mut inside_repo = false;
                for ancestor in Path::new(&root).ancestors() {
                    if has_git_marker(ancestor)? {
                        inside_repo = true;
                        break;
                    }
                }
                if !inside_repo {
                    self.workspace_dirty_cache.put(&root, None);
                    Arc::new(Vec::new())
                } else {
                    let files = Arc::new(
                        self.require_workspace_host()?
                            .inspect_workspace(&root, None)
                            .await?
                            .changed_files,
                    );
                    self.workspace_dirty_cache
                        .put(&root, Some(Arc::clone(&files)));
                    files
                }
            }
        };
        file_io(move || directory.entries(path.as_deref(), &changed)).await
    }

    /// The last commit is read through the workspace host's Git, never the file system, and
    /// only below the folder already bound to this conversation; it never binds one.
    pub(crate) async fn list_committed_entries(
        &self,
        id: &str,
        raw: &str,
    ) -> AppResult<Vec<WorkspaceFileEntry>> {
        let (root, _) = Self::editor_folder(&self.store.get_conversation(id)?)?;
        let path = snapshot_path(raw, true)?;
        Ok(self
            .require_workspace_host()?
            .list_committed_entries(&root, &path)
            .await?
            .into_iter()
            .filter(|entry| protected(Path::new(&entry.rel_path)).is_none())
            .collect())
    }

    pub(crate) async fn read_committed_file(
        &self,
        id: &str,
        raw: &str,
    ) -> AppResult<WorkspaceFileContent> {
        let (root, _) = Self::editor_folder(&self.store.get_conversation(id)?)?;
        let path = snapshot_path(raw, false)?;
        let (commit, size, bytes) = self
            .require_workspace_host()?
            .read_committed_file(&root, &path, MAX_WORKSPACE_READ_BYTES)
            .await?;
        Ok(WorkspaceFileContent {
            revision: Some(commit),
            ..text_content(path, size, bytes)
        })
    }

    pub(crate) async fn init_workspace_git(
        &self,
        id: &str,
        sink: &dyn EventSink,
    ) -> AppResult<WorkspaceStatus> {
        let (root, directory, _lock) = self.writable_folder(id, sink).await?;
        let host = self.require_workspace_host()?;
        if !host.is_git_worktree(&root).await? {
            host.init_git(&root, directory.into_std_file()).await?;
        }
        self.workspace_dirty_cache.invalidate(&root);
        self.get_workspace_status(id).await
    }
}

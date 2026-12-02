use crate::local_folders::has_git_marker;
use crate::AppContext;
use core::guard::mode_policy::{require_mode_capability, ModeCapability};
use core::guard::workspace_files::WorkspaceFileContent;
use core::guard::workspace_files::{
    protected, snapshot_path, text_content, WorkspaceDirectory, MAX_WORKSPACE_READ_BYTES,
};
use core::run::concurrency::workspace_write_lock_key;
use kernel::WorkspaceFileEntry;
use kernel::{
    AppError, AppResult, Conversation, ErrorClass, EventSink, WorkspaceEntryOp, WorkspaceStatus,
};
use std::path::Path;
use tokio::sync::OwnedMutexGuard;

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
            self.runner
                .ensure_workspace(conversation, None, sink)
                .await?;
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
            .runner
            .resource_locks()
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
                .runner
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
        let (_, root, lock) = self.writable_folder(id, sink).await?;
        let file = root.file(raw)?;
        let revision = revision.map(str::to_owned);
        file_io(move || {
            let _lease = lock;
            file.save(content, revision.as_deref())
        })
        .await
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
        let (_, root, lock) = self.writable_folder(id, sink).await?;
        let path = raw.to_owned();
        let target = target.map(str::to_owned);
        file_io(move || {
            let _lease = lock;
            root.mutate(op, &path, target.as_deref(), recursive)
        })
        .await
    }

    pub(crate) async fn list_workspace_entries(
        &self,
        id: &str,
        raw: Option<&str>,
        sink: &dyn EventSink,
    ) -> AppResult<Vec<WorkspaceFileEntry>> {
        let (root, directory) = Self::editor_folder(
            &self
                .runner
                .ensure_workspace(self.store.get_conversation(id)?, None, sink)
                .await?,
        )?;
        let path = raw.map(str::to_owned);
        let mut inside_repository = false;
        for ancestor in Path::new(&root).ancestors() {
            if has_git_marker(ancestor)? {
                inside_repository = true;
                break;
            }
        }
        let changed = if inside_repository {
            self.require_workspace_host()?
                .inspect_workspace(&root, None)
                .await?
                .changed_files
        } else {
            Vec::new()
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
        let entries = self
            .require_workspace_host()?
            .list_committed_entries(&root, &path)
            .await?;
        Ok(entries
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
        // The commit, not the content hash, identifies what a quote from this view refers to.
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
        self.get_workspace_status(id).await
    }
}

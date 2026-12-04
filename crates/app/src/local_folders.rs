use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use core::guard::workspace_files::{bindable_directory, protected, text_path, WorkspaceDirectory};
use kernel::{AppError, AppResult, Store};

use crate::AppContext;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct LocalDirEntry {
    pub name: String,
    pub path: String,
    pub is_git_repo: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct BrowseLocalDirsResult {
    pub current_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub parent_path: Option<String>,
    pub directories: Vec<LocalDirEntry>,
    pub recent_folders: Vec<String>,
}

/// The conversation after its folder binding was stored. `cleanup_error` reports that removing
/// the previous workspace's creation receipt failed after the binding was saved; the switch
/// itself succeeded and the cleanup retries on the next binding change or start.
#[derive(Debug, Clone, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceBinding {
    #[serde(flatten)]
    #[ts(flatten)]
    pub conversation: kernel::Conversation,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub cleanup_error: Option<kernel::AppErrorPayload>,
}

pub(super) fn has_git_marker(path: &Path) -> AppResult<bool> {
    match fs::symlink_metadata(path.join(".git")) {
        Ok(meta) => Ok(meta.is_dir() || meta.is_file()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err.into()),
    }
}

impl AppContext {
    /// Binds a local folder (or none). Choosing a folder also moves the conversation off its SSH
    /// server in the same transaction. A cleanup failure after that commit is reported on the
    /// result, never as a failed switch, because the stored binding has already changed.
    pub fn bind_workspace(
        &self,
        conversation_id: &str,
        workspace_root: Option<&str>,
    ) -> AppResult<WorkspaceBinding> {
        let normalized = workspace_root
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(bindable_directory)
            .transpose()?;
        let previous = self.store.pending_workspace_root(conversation_id)?;
        let conversation = self
            .store
            .bind_local_workspace(conversation_id, normalized.as_deref())?;
        tracing::info!(
            module = "WKS",
            code = "WKS-001",
            conversation_id,
            workspace_root = conversation.workspace_root.as_deref().unwrap_or(""),
            "Updated conversation workspace binding"
        );
        let cleanup_error = self
            .store
            .discard_workspace_receipts(
                previous.as_deref(),
                &core::guard::workspace_files::create_reserved_directory,
            )
            .err()
            .map(|error| {
                tracing::warn!(module = "WKS", code = %error.code(), conversation_id, %error,
                    "The binding was saved; cleanup of the previous workspace receipt is pending");
                error.to_payload()
            });
        Ok(WorkspaceBinding {
            conversation,
            cleanup_error,
        })
    }

    pub(crate) fn workspace_target(
        &self,
        conversation: &kernel::Conversation,
        name: Option<&str>,
    ) -> AppResult<PathBuf> {
        if let Some(root) = conversation
            .worktree_path
            .as_ref()
            .or(conversation.workspace_root.as_ref())
        {
            return Ok(root.into());
        }
        if let Some(owner_id) = &conversation.workspace_owner_id {
            let owner = self.store.get_conversation(owner_id)?;
            if owner.workspace_owner_id.is_some() {
                return Err(AppError::Storage(
                    "Related chat has a non-canonical workspace owner".into(),
                ));
            }
            return self.workspace_target(&owner, name);
        }
        if let Some(root) = self.store.pending_workspace_root(&conversation.id)? {
            return Ok(root.into());
        }
        let documents = self
            .workspace_documents
            .as_deref()
            .filter(|root| root.is_absolute())
            .ok_or_else(|| {
                AppError::coded(
                    "WKS-037",
                    kernel::ErrorClass::UserFixable,
                    "No absolute Documents directory is available on this host",
                )
            })?;
        let title = name
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map_or(conversation.title.as_str(), |value| value);
        let mut project = String::new();
        for ch in title.chars().take(50) {
            if ch.is_alphanumeric() || ch == '_' {
                project.push(ch);
            } else if !project.is_empty() && !project.ends_with('-') {
                project.push('-');
            }
        }
        let project = project.trim_end_matches('-');
        let project = if project.is_empty() {
            "workspace"
        } else {
            project
        };
        let parent = core::guard::workspace_files::managed_documents_destination(documents)?
            .join("noexp")
            .join(chrono::Local::now().format("%Y-%m-%d").to_string());
        let mut suffix = kernel::sha256_hex(conversation.id.as_bytes());
        loop {
            let path = parent.join(format!("{project}-{}", &suffix[..12]));
            match fs::symlink_metadata(&path) {
                Ok(_) => suffix = uuid::Uuid::new_v4().simple().to_string(),
                Err(err)
                    if matches!(
                        err.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) =>
                {
                    return Ok(path);
                }
                Err(err) => return Err(err.into()),
            }
        }
    }

    pub(crate) async fn ensure_workspace(
        &self,
        conversation: kernel::Conversation,
        name: Option<&str>,
        sink: &dyn kernel::EventSink,
    ) -> AppResult<kernel::Conversation> {
        if conversation.workspace_root.is_some() {
            return Ok(conversation);
        }
        let target = self.workspace_target(&conversation, name)?;
        self.provision_workspace(conversation, &target, sink).await
    }

    async fn provision_workspace(
        &self,
        conversation: kernel::Conversation,
        target: &Path,
        sink: &dyn kernel::EventSink,
    ) -> AppResult<kernel::Conversation> {
        if conversation.workspace_root.is_some() {
            return Ok(conversation);
        }
        let id = conversation.id;
        let proposed = text_path(target)?.to_owned();
        let store = std::sync::Arc::clone(&self.store);
        let (conversation, created) = tokio::task::spawn_blocking(move || {
            let created = store.provision_workspace(
                &id,
                &proposed,
                &core::guard::workspace_files::create_reserved_directory,
            )?;
            Ok::<_, AppError>((store.get_conversation(&id)?, created))
        })
        .await
        .map_err(|err| AppError::Internal(format!("Workspace creation task failed: {err}")))??;
        if let Some(workspace_root) = created {
            tracing::info!(
                code = "WKS-034",
                conversation_id = %conversation.id,
                %workspace_root,
                "Created conversation workspace"
            );
            sink.emit(kernel::RunEvent::ConversationWorkspaceCreated(
                kernel::ConversationWorkspaceCreatedPayload {
                    conversation_id: conversation.id.clone(),
                    workspace_root,
                },
            ));
        }
        Ok(conversation)
    }

    pub(crate) async fn activate_workspace_target(
        &self,
        id: &str,
        mode: kernel::PermissionMode,
        expected: &Path,
        sink: &dyn kernel::EventSink,
    ) -> AppResult<()> {
        let current = self.store.get_conversation(id)?;
        if current.permission_mode != mode {
            return Err(AppError::coded(
                "PRM-014",
                kernel::ErrorClass::UserFixable,
                "Permissions changed while this action waited. Retry the action.",
            ));
        }
        let actual = self.provision_workspace(current, expected, sink).await?;
        let root = actual
            .worktree_path
            .as_deref()
            .or(actual.workspace_root.as_deref())
            .map(Path::new);
        if root != Some(expected) {
            return Err(AppError::coded(
                "WKS-033",
                kernel::ErrorClass::UserFixable,
                "The bound workspace changed while this action waited. Retry the action.",
            ));
        }
        WorkspaceDirectory::open(expected, actual.worktree_path.is_some())?;
        Ok(())
    }

    pub(crate) async fn create_workspace(
        &self,
        id: &str,
        name: Option<&str>,
        sink: &dyn kernel::EventSink,
    ) -> AppResult<kernel::WorkspaceStatus> {
        let conversation = self.store.get_conversation(id)?;
        self.ensure_workspace(conversation, name, sink).await?;
        self.get_workspace_status(id).await
    }

    pub(crate) async fn reveal_workspace(&self, id: &str) -> AppResult<bool> {
        let conversation = self.store.get_conversation(id)?;
        let path = Self::active_workspace_dir(&conversation)?;
        WorkspaceDirectory::open(Path::new(&path), conversation.worktree_path.is_some())?;
        self.require_workspace_host()?
            .reveal_directory(&path)
            .await?;
        Ok(true)
    }

    pub(crate) async fn pick_native_folder(&self) -> AppResult<Option<String>> {
        self.require_workspace_host()?
            .pick_native_folder()
            .await?
            .as_deref()
            .map(bindable_directory)
            .transpose()
    }

    pub(crate) async fn browse_local_directories(
        &self,
        path: Option<&str>,
    ) -> AppResult<BrowseLocalDirsResult> {
        let home = || {
            kernel::home_dir().ok_or_else(|| {
                AppError::InvalidInput("Neither HOME nor USERPROFILE names a home directory".into())
            })
        };
        let requested = match path {
            None | Some("~") => home()?,
            Some(raw) if raw.starts_with("~/") => home()?.join(&raw[2..]),
            Some(raw) => PathBuf::from(raw),
        };
        let current = PathBuf::from(bindable_directory(text_path(&requested)?)?);
        let mut directories = Vec::new();
        let directory = WorkspaceDirectory::open(&current, false)?;
        for child in directory.folder_names()? {
            let path = current.join(&child);
            let is_git_repo = has_git_marker(&path)?
                && self
                    .require_workspace_host()?
                    .is_git_worktree(text_path(&path)?)
                    .await?;
            directories.push(LocalDirEntry {
                name: child,
                path: text_path(&path)?.to_owned(),
                is_git_repo,
            });
        }
        directories.sort_by(|a, b| a.name.cmp(&b.name));
        let recent_folders = self
            .store
            .recent_workspace_roots(12)?
            .into_iter()
            .filter(|path| protected(Path::new(path)).is_none())
            .collect();
        Ok(BrowseLocalDirsResult {
            current_path: text_path(&current)?.to_owned(),
            parent_path: current
                .parent()
                .map(text_path)
                .transpose()?
                .map(str::to_owned),
            directories,
            recent_folders,
        })
    }
}

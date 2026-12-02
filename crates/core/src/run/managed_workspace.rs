use std::path::{Path, PathBuf};

use chrono::Local;
use kernel::{
    AppError, AppResult, Conversation, ConversationWorkspaceCreatedPayload, ErrorClass, EventSink,
    RunEvent,
};
use uuid::Uuid;

use super::RunEngine;
use crate::guard::workspace_files::{
    create_reserved_directory, managed_documents_destination, text_path,
};

impl RunEngine {
    /// Choose a proposed location for authorization without changing the database or filesystem.
    pub fn workspace_target(
        &self,
        conversation: &Conversation,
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
                    ErrorClass::UserFixable,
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
        let parent = managed_documents_destination(documents)?
            .join("noexp")
            .join(Local::now().format("%Y-%m-%d").to_string());
        let mut suffix = kernel::sha256_hex(conversation.id.as_bytes());
        loop {
            let path = parent.join(format!("{project}-{}", &suffix[..12]));
            match std::fs::symlink_metadata(&path) {
                Ok(_) => suffix = Uuid::new_v4().simple().to_string(),
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                    ) =>
                {
                    return Ok(path)
                }
                Err(err) => return Err(err.into()),
            }
        }
    }

    pub async fn ensure_workspace(
        &self,
        conversation: Conversation,
        name: Option<&str>,
        sink: &dyn EventSink,
    ) -> AppResult<Conversation> {
        if conversation.workspace_root.is_some() {
            return Ok(conversation);
        }
        let target = self.workspace_target(&conversation, name)?;
        self.provision_workspace(conversation, &target, sink).await
    }

    pub async fn provision_workspace(
        &self,
        conversation: Conversation,
        target: &Path,
        sink: &dyn EventSink,
    ) -> AppResult<Conversation> {
        if conversation.workspace_root.is_some() {
            return Ok(conversation);
        }
        let id = conversation.id;
        let proposed = text_path(target)?.to_owned();
        let store = self.store.clone();
        let (conversation, created) = tokio::task::spawn_blocking(move || {
            let created = store.provision_workspace(&id, &proposed, &create_reserved_directory)?;
            Ok::<_, AppError>((store.get_conversation(&id)?, created))
        })
        .await
        .map_err(|err| AppError::Internal(format!("Workspace creation task failed: {err}")))??;
        if let Some(workspace_root) = created {
            tracing::info!(code = "WKS-034", conversation_id = %conversation.id, %workspace_root, "Created conversation workspace");
            sink.emit(RunEvent::ConversationWorkspaceCreated(
                ConversationWorkspaceCreatedPayload {
                    conversation_id: conversation.id.clone(),
                    workspace_root,
                },
            ));
        }
        Ok(conversation)
    }

    /// Open only the location and permission mode authorized for this action.
    pub async fn activate_workspace_target(
        &self,
        id: &str,
        mode: kernel::PermissionMode,
        expected: &Path,
        sink: &dyn EventSink,
    ) -> AppResult<()> {
        let current = self.store.get_conversation(id)?;
        if current.permission_mode != mode {
            return Err(AppError::coded(
                "PRM-014",
                ErrorClass::UserFixable,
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
                ErrorClass::UserFixable,
                "The bound workspace changed while this action waited. Retry the action.",
            ));
        }
        crate::guard::workspace_files::WorkspaceDirectory::open(
            expected,
            actual.worktree_path.is_some(),
        )?;
        Ok(())
    }
}

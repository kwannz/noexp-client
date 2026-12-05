//! 职责：让历史修改、终端执行与新回合启动共享原子工作区登记边界。
//! 边界与依赖：复用 PiRuntime 生命周期锁、规范路径解析和 SQLite 待恢复状态，不拥有进程。
//! 核心不变量：重叠目录的历史修改与终端生命周期互斥；终端和正常回合仍可并行。

use super::runtime::{lock_std, PiRuntime};
use core::guard::workspace_sandbox::normalized_workspace_path;
use kernel::{AppError, AppResult, Conversation};
use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum HistoryWorkspace {
    Folder(PathBuf),
    Conversation(String),
}

impl HistoryWorkspace {
    fn from_conversation(conv: &Conversation) -> AppResult<Self> {
        match conv
            .worktree_path
            .as_deref()
            .or(conv.workspace_root.as_deref())
        {
            Some(root) => Ok(Self::Folder(normalized_workspace_path(Path::new(root))?)),
            None => Ok(Self::Conversation(conv.id.clone())),
        }
    }

    fn overlaps(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Folder(a), Self::Folder(b)) => a.starts_with(b) || b.starts_with(a),
            _ => self == other,
        }
    }
}

pub(crate) struct HistoryEditGuard {
    runtime: PiRuntime,
    workspace: Option<HistoryWorkspace>,
    conversation_id: String,
}

impl Drop for HistoryEditGuard {
    fn drop(&mut self) {
        let mut editing = lock_std(&self.runtime.inner.history_editing);
        editing.remove(&HistoryWorkspace::Conversation(
            self.conversation_id.clone(),
        ));
        if let Some(workspace) = &self.workspace {
            editing.remove(workspace);
        }
    }
}

pub(crate) struct TerminalWorkspaceGuard {
    runtime: PiRuntime,
    owner: TerminalWorkspace,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct TerminalWorkspace {
    path: PathBuf,
    conversation_id: Option<String>,
}

impl Drop for TerminalWorkspaceGuard {
    fn drop(&mut self) {
        let mut workspaces = lock_std(&self.runtime.inner.terminal_workspaces);
        let count = workspaces
            .get_mut(&self.owner)
            .expect("active terminal workspace lease");
        *count -= 1;
        if *count == 0 {
            workspaces.remove(&self.owner);
        }
    }
}

impl PiRuntime {
    pub(crate) fn history_busy_error() -> AppError {
        AppError::coded(
            "WKS-060",
            kernel::ErrorClass::UserFixable,
            "Stop active conversations using this workspace before changing its history",
        )
    }

    pub(crate) fn begin_terminal_workspace(
        &self,
        root: &Path,
        conversation_id: Option<&str>,
    ) -> AppResult<TerminalWorkspaceGuard> {
        let _lifecycle = lock_std(&self.inner.lifecycle_gate);
        if let Some(id) = conversation_id {
            self.require_history_ready(id)?;
        }
        let path = normalized_workspace_path(root)?;
        self.require_workspace_history_ready(&HistoryWorkspace::Folder(path.clone()))?;
        let owner = TerminalWorkspace {
            path,
            conversation_id: conversation_id.map(str::to_owned),
        };
        *lock_std(&self.inner.terminal_workspaces)
            .entry(owner.clone())
            .or_default() += 1;
        Ok(TerminalWorkspaceGuard {
            runtime: self.clone(),
            owner,
        })
    }

    pub(crate) fn has_conversation_terminal(&self, conversation_id: &str) -> bool {
        lock_std(&self.inner.terminal_workspaces)
            .keys()
            .any(|owner| owner.conversation_id.as_deref() == Some(conversation_id))
    }

    pub(crate) fn begin_history_edit(&self, conversation_id: &str) -> AppResult<HistoryEditGuard> {
        let _lifecycle = lock_std(&self.inner.lifecycle_gate);
        self.require_history_ready(conversation_id)?;
        let workspace =
            HistoryWorkspace::from_conversation(&self.store().get_conversation(conversation_id)?)?;
        if lock_std(&self.inner.terminal_workspaces)
            .keys()
            .any(|owner| workspace.overlaps(&HistoryWorkspace::Folder(owner.path.clone())))
        {
            return Err(AppError::InvalidInput(
                "Stop terminal commands using this workspace before changing its history".into(),
            ));
        }
        let active_ids: Vec<String> = lock_std(&self.inner.active_runs)
            .iter()
            .map(|run| run.conversation_id.clone())
            .collect();
        for conv in self.store().list_conversations(None)? {
            let busy = active_ids.contains(&conv.id)
                || self.is_conversation_active(&conv.id)
                || self.is_compacting(&conv.id);
            if busy && workspace.overlaps(&HistoryWorkspace::from_conversation(&conv)?) {
                return Err(Self::history_busy_error());
            }
        }
        let mut editing = lock_std(&self.inner.history_editing);
        editing.insert(workspace.clone());
        editing.insert(HistoryWorkspace::Conversation(conversation_id.into()));
        Ok(HistoryEditGuard {
            runtime: self.clone(),
            workspace: Some(workspace),
            conversation_id: conversation_id.into(),
        })
    }

    pub(crate) fn begin_conversation_change(
        &self,
        conversation_id: &str,
    ) -> AppResult<HistoryEditGuard> {
        let _lifecycle = lock_std(&self.inner.lifecycle_gate);
        self.require_history_ready(conversation_id)?;
        lock_std(&self.inner.history_editing)
            .insert(HistoryWorkspace::Conversation(conversation_id.into()));
        Ok(HistoryEditGuard {
            runtime: self.clone(),
            workspace: None,
            conversation_id: conversation_id.into(),
        })
    }

    fn require_workspace_history_ready(&self, workspace: &HistoryWorkspace) -> AppResult<()> {
        if lock_std(&self.inner.history_editing)
            .iter()
            .any(|editing| workspace.overlaps(editing))
        {
            return Err(AppError::InvalidInput(
                "Wait for the history operation to finish".into(),
            ));
        }
        if matches!(workspace, HistoryWorkspace::Conversation(_)) {
            return Ok(());
        }
        for pending in self.store().pending_undo_intents()? {
            let pending_workspace = HistoryWorkspace::Folder(normalized_workspace_path(
                Path::new(&pending.workspace_path),
            )?);
            if workspace.overlaps(&pending_workspace) {
                return Err(AppError::InvalidInput("History recovery is unfinished. Restart the application to finish restoring this workspace.".into()));
            }
        }
        Ok(())
    }

    pub(super) fn require_history_ready(&self, conversation_id: &str) -> AppResult<()> {
        self.store().require_history_ready(conversation_id)?;
        self.require_workspace_history_ready(&HistoryWorkspace::Conversation(
            conversation_id.into(),
        ))?;
        self.require_workspace_history_ready(&HistoryWorkspace::from_conversation(
            &self.store().get_conversation(conversation_id)?,
        )?)
    }
}

#[cfg(test)]
mod tests {
    use crate::AppContext;
    use store::SecretBackendMode;
    use tokio::sync::watch;

    #[test]
    fn history_edit_and_sub_turn_registration_exclude_each_other() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let temp = tempfile::tempdir().unwrap();
            let ctx = AppContext::open_with_secret_mode(
                &temp.path().join("history-lease.db"),
                SecretBackendMode::File,
            )
            .unwrap();
            let conv = ctx
                .create_conversation(Some("Lease boundary".into()), None, None)
                .unwrap();
            let edit = ctx.pi.begin_history_edit(&conv.id).unwrap();
            let (cancel, _) = watch::channel(false);
            let attempted =
                ctx.pi
                    .register_ephemeral_run_guarded("during-history", &conv.id, cancel);
            assert!(
                !ctx.pi.cancel_run("during-history"),
                "sub-turn registered while history lease was held"
            );
            assert!(attempted.is_err());
            drop(edit);
            let (cancel, _) = watch::channel(false);
            let running = ctx
                .pi
                .register_ephemeral_run_guarded("before-history", &conv.id, cancel)
                .unwrap();
            assert!(ctx.pi.begin_history_edit(&conv.id).is_err());
            drop(running);
            assert!(ctx.pi.begin_history_edit(&conv.id).is_ok());
        });
    }

    #[test]
    fn history_guard_refuses_rebinding_branch_switch_and_deletion() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let temp = tempfile::tempdir().unwrap();
                let a = temp.path().join("a");
                let b = temp.path().join("b");
                std::fs::create_dir(&a).unwrap();
                std::fs::create_dir(&b).unwrap();
                let ctx = AppContext::open_with_secret_mode(
                    temp.path().join("app.db"),
                    SecretBackendMode::File,
                )
                .unwrap();
                let conv = ctx.create_conversation(None, None, None).unwrap();
                ctx.bind_workspace(&conv.id, a.to_str()).unwrap();
                let parent = ctx
                    .store
                    .add_message_branch(
                        &conv.id,
                        None,
                        kernel::MessageRole::User,
                        None,
                        "question".into(),
                        None,
                        vec![],
                        None,
                    )
                    .unwrap();
                let child = ctx
                    .store
                    .add_message_branch(
                        &conv.id,
                        Some(parent.id.clone()),
                        kernel::MessageRole::Assistant,
                        None,
                        "answer".into(),
                        None,
                        vec![],
                        None,
                    )
                    .unwrap();
                let guard = ctx.pi.begin_history_edit(&conv.id).unwrap();
                assert!(
                    ctx.bind_workspace(&conv.id, b.to_str()).is_err(),
                    "binding changed while history owns its conversation"
                );
                assert!(ctx.bind_workspace(&conv.id, None).is_err());
                assert!(ctx.switch_branch(&conv.id, &parent.id, &child.id).is_err());
                assert!(ctx.delete_conversation(&conv.id).await.is_err());
                assert!(ctx.store.get_conversation(&conv.id).is_ok());
                drop(guard);
                ctx.switch_branch(&conv.id, &parent.id, &child.id).unwrap();
                ctx.bind_workspace(&conv.id, b.to_str()).unwrap();
                assert!(ctx.delete_conversation(&conv.id).await.unwrap());
            });
    }

    fn workspace_context() -> (tempfile::TempDir, AppContext, String, std::path::PathBuf) {
        let data = tempfile::tempdir().unwrap();
        let root = data.path().join("workspace");
        std::fs::create_dir(&root).unwrap();
        let ctx =
            AppContext::open_with_secret_mode(data.path().join("app.db"), SecretBackendMode::File)
                .unwrap();
        let conv = ctx.create_conversation(None, None, None).unwrap();
        ctx.store
            .update_conversation_permission(&conv.id, kernel::PermissionMode::Yolo)
            .unwrap();
        ctx.bind_workspace(&conv.id, root.to_str()).unwrap();
        (data, ctx, conv.id, root)
    }

    #[test]
    fn conversation_deletion_waits_for_terminal_registration_to_finish() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let (_data, ctx, id, root) = workspace_context();
                let terminal = ctx.pi.begin_terminal_workspace(&root, Some(&id)).unwrap();
                let deletion = ctx.delete_conversation(&id);
                tokio::pin!(deletion);
                assert!(
                    tokio::time::timeout(std::time::Duration::from_millis(20), &mut deletion)
                        .await
                        .is_err(),
                    "conversation disappeared before its terminal registration finished"
                );
                assert!(ctx.store.get_conversation(&id).is_ok());
                assert!(ctx.pi.begin_terminal_workspace(&root, Some(&id)).is_err());
                drop(terminal);
                assert!(deletion.await.unwrap());
            });
    }

    #[cfg(unix)]
    #[test]
    fn history_guard_blocks_actual_terminal_and_git_commit_before_they_start() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let (_data, ctx, id, root) = workspace_context();
                for args in [
                    vec!["init", "--quiet"],
                    vec!["config", "user.name", "Lease test"],
                    vec!["config", "user.email", "lease@example.invalid"],
                ] {
                    assert!(std::process::Command::new("git")
                        .args(args)
                        .current_dir(&root)
                        .status()
                        .unwrap()
                        .success());
                }
                let responder = ctx.clone();
                let sink: std::sync::Arc<dyn kernel::EventSink> =
                    std::sync::Arc::new(move |event| {
                        if let kernel::RunEvent::AskRequired(request) = event {
                            responder
                                .resolve_ask_with_decision(
                                    &request.request_id,
                                    true,
                                    None,
                                    None,
                                    &|_: kernel::RunEvent| {},
                                )
                                .unwrap();
                        }
                    });
                let command = serde_json::json!({
                    "cmd": "execute_interactive_terminal",
                    "args": {
                        "req": {
                            "execId": "history-first",
                            "conversationId": id,
                            "command": "printf accepted > result.txt"
                        },
                        "size": {"rows": 24, "cols": 80}
                    }
                });
                let guard = ctx.pi.begin_history_edit(&id).unwrap();
                assert!(ctx
                    .dispatch_desktop(command.clone(), sink.clone())
                    .await
                    .unwrap_err()
                    .to_string()
                    .contains("history"));
                assert!(!root.join("result.txt").exists());
                assert!(ctx
                    .commit_workspace_changes(&id, "test", "", &["result.txt".into()], sink.clone())
                    .await
                    .unwrap_err()
                    .to_string()
                    .contains("history"));
                drop(guard);
                let finished = ctx.dispatch_desktop(command, sink.clone()).await.unwrap();
                assert_eq!(finished["exitCode"], 0);
                assert_eq!(
                    std::fs::read_to_string(root.join("result.txt")).unwrap(),
                    "accepted"
                );
                ctx.commit_workspace_changes(&id, "test", "", &["result.txt".into()], sink)
                    .await
                    .unwrap();
                assert!(std::process::Command::new("git")
                    .args(["rev-parse", "--verify", "HEAD"])
                    .current_dir(&root)
                    .output()
                    .unwrap()
                    .status
                    .success());
                assert!(ctx.pi.begin_history_edit(&id).is_ok());
            });
    }

    #[cfg(unix)]
    #[test]
    fn normalized_overlapping_terminal_leases_count_all_owners_and_allow_normal_runs() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let (data, ctx, id, root) = workspace_context();
                let child = root.join("child");
                let other = data.path().join("other");
                std::fs::create_dir(&child).unwrap();
                std::fs::create_dir(&other).unwrap();
                let alias = data.path().join("alias");
                std::os::unix::fs::symlink(&root, &alias).unwrap();
                let first = ctx
                    .pi
                    .begin_terminal_workspace(&alias.join("child/.."), Some(&id))
                    .unwrap();
                let second = ctx.pi.begin_terminal_workspace(&child, Some(&id)).unwrap();
                let same_root = ctx.pi.begin_terminal_workspace(&root, Some(&id)).unwrap();
                let unrelated = ctx.pi.begin_terminal_workspace(&other, None).unwrap();
                let (cancel, _) = watch::channel(false);
                let run = ctx
                    .pi
                    .register_ephemeral_run_guarded("normal-turn", &id, cancel)
                    .unwrap();
                assert!(ctx.pi.begin_history_edit(&id).is_err());
                drop(run);
                drop(first);
                assert!(ctx.pi.begin_history_edit(&id).is_err());
                drop(second);
                assert!(ctx.pi.begin_history_edit(&id).is_err());
                drop(same_root);
                let history = ctx.pi.begin_history_edit(&id).unwrap();
                assert!(ctx.pi.begin_terminal_workspace(&child, None).is_err());
                assert!(ctx
                    .pi
                    .begin_terminal_workspace(root.parent().unwrap(), None)
                    .is_err());
                drop(history);
                drop(unrelated);
                assert!(ctx.pi.begin_terminal_workspace(&child, Some(&id)).is_ok());
            });
    }

    #[test]
    fn concurrent_history_and_terminal_registration_have_only_one_winner() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let (_data, ctx, id, root) = workspace_context();
                for _ in 0..32 {
                    let boundary = std::sync::Barrier::new(2);
                    let (history, terminal) = std::thread::scope(|scope| {
                        let history = scope.spawn(|| {
                            boundary.wait();
                            let guard = ctx.pi.begin_history_edit(&id);
                            boundary.wait();
                            guard.is_ok()
                        });
                        let terminal = scope.spawn(|| {
                            boundary.wait();
                            let guard = ctx.pi.begin_terminal_workspace(&root, Some(&id));
                            boundary.wait();
                            guard.is_ok()
                        });
                        (history.join().unwrap(), terminal.join().unwrap())
                    });
                    assert_ne!(
                        history, terminal,
                        "both operations crossed the lifecycle boundary"
                    );
                }
            });
    }
}

//! 职责：让历史修改与新回合启动共享同一个原子登记边界。
//! 边界与依赖：仅访问 PiRuntime 的进程内活动表与 SQLite 待恢复状态。
//! 核心不变量：历史修改期间不允许启动消息、重试、群聊或压缩；守卫释放不会遗留忙状态。

use super::runtime::{lock_std, PiRuntime};
use kernel::{AppError, AppResult};

pub(crate) struct HistoryEditGuard {
    runtime: PiRuntime,
    workspace_key: String,
}

impl Drop for HistoryEditGuard {
    fn drop(&mut self) {
        lock_std(&self.runtime.inner.history_editing).remove(&self.workspace_key);
    }
}

impl PiRuntime {
    pub(crate) fn begin_history_edit(&self, conversation_id: &str) -> AppResult<HistoryEditGuard> {
        let _lifecycle = lock_std(&self.inner.lifecycle_gate);
        self.require_history_ready(conversation_id)?;
        let workspace_key = self.history_workspace_key(conversation_id)?;
        let active_ids: Vec<String> = lock_std(&self.inner.active_runs)
            .iter()
            .map(|run| run.conversation_id.clone())
            .collect();
        let related_busy = self.store().list_conversations(None)?.iter().any(|conv| {
            let key = conv
                .worktree_path
                .as_deref()
                .or(conv.workspace_root.as_deref())
                .unwrap_or(&conv.id);
            key == workspace_key
                && (active_ids.contains(&conv.id)
                    || self.is_conversation_active(&conv.id)
                    || self.is_compacting(&conv.id))
        });
        if related_busy {
            return Err(AppError::InvalidInput(
                "Stop active conversations using this workspace before changing its history".into(),
            ));
        }
        lock_std(&self.inner.history_editing).insert(workspace_key.clone());
        Ok(HistoryEditGuard {
            runtime: self.clone(),
            workspace_key,
        })
    }

    fn history_workspace_key(&self, conversation_id: &str) -> AppResult<String> {
        let conv = self.store().get_conversation(conversation_id)?;
        Ok(conv
            .worktree_path
            .or(conv.workspace_root)
            .unwrap_or(conv.id))
    }

    pub(super) fn require_history_ready(&self, conversation_id: &str) -> AppResult<()> {
        self.store().require_history_ready(conversation_id)?;
        if lock_std(&self.inner.history_editing)
            .contains(&self.history_workspace_key(conversation_id)?)
        {
            return Err(AppError::InvalidInput(
                "Wait for the history operation to finish".into(),
            ));
        }
        Ok(())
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
}

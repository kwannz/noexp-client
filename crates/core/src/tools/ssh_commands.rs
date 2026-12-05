//! 职责：登记单个 SSH 主机的命令入场、取消和实际完成租约。
//! 边界与依赖：由 SshManager 在主机门禁内入场；运行期间只持读租约，不阻塞停止发起。
//! 核心不变量：删除先取消并等待所有命令退出；调用者中断时仍报告远端结束未确认。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::{watch, OwnedRwLockReadGuard, RwLock};

use kernel::{AppError, AppResult, SshRawOutput};

pub(super) struct CommandGroup {
    active: Arc<RwLock<()>>,
    cancel: watch::Sender<bool>,
    unconfirmed: AtomicBool,
}

impl Default for CommandGroup {
    fn default() -> Self {
        Self {
            active: Arc::default(),
            cancel: watch::channel(false).0,
            unconfirmed: AtomicBool::new(false),
        }
    }
}

impl CommandGroup {
    pub(super) async fn admit(self: &Arc<Self>) -> CommandLease {
        CommandLease {
            _active: Arc::clone(&self.active).read_owned().await,
            group: Arc::clone(self),
            settled: false,
        }
    }

    pub(super) fn reopen(&self) {
        self.cancel.send_replace(false);
    }

    pub(super) async fn stop_and_drain(&self) {
        self.cancel.send_replace(true);
        let _drained = self.active.write().await;
    }

    pub(super) fn take_unconfirmed(&self) -> bool {
        self.unconfirmed.swap(false, Ordering::AcqRel)
    }
}

pub(super) struct CommandLease {
    _active: OwnedRwLockReadGuard<()>,
    group: Arc<CommandGroup>,
    settled: bool,
}

impl CommandLease {
    pub(super) fn cancellation(
        &self,
        caller: Option<watch::Receiver<bool>>,
    ) -> watch::Receiver<bool> {
        let own = self.group.cancel.subscribe();
        match caller {
            Some(caller) => crate::combine_cancel_receivers(caller, own),
            None => own,
        }
    }

    pub(super) fn finish(&mut self, outcome: &AppResult<SshRawOutput>) {
        let unconfirmed = match outcome {
            Err(AppError::Cancelled(message)) => {
                super::ssh_manager::ssh_cancel_left_remote_running(message)
            }
            Err(error) => error.to_string().contains("may still be running"),
            Ok(_) => false,
        };
        if unconfirmed && *self.group.cancel.borrow() {
            // Caller-only cancellation already returns its warning to that caller. Carry
            // uncertainty into Disconnect only when this lease belongs to its drain.
            self.group.unconfirmed.store(true, Ordering::Release);
        }
        self.settled = true;
    }
}

impl Drop for CommandLease {
    fn drop(&mut self) {
        if !self.settled {
            self.group.unconfirmed.store(true, Ordering::Release);
        }
    }
}

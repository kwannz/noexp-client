//! 职责：持有 PTY 控制端、进程树和输入输出句柄。
//! 边界与依赖：由 process.rs 唯一派生入口构造，终端注册表管理其生命周期。
//! 核心不变量：句柄释放或终止必须同时关闭前台进程组与会话主进程组。

use super::ProcessTree;
use kernel::{AppError, AppResult, TerminalSignal, TerminalSize};
use portable_pty::{Child, ChildKiller, MasterPty, PtySize};
use std::io::{Read, Write};

pub(crate) struct PtyControl {
    pub(super) master: Box<dyn MasterPty + Send>,
    pub(super) killer: Box<dyn ChildKiller + Send + Sync>,
    pub(super) tree: ProcessTree,
}

pub(crate) struct SpawnedPty {
    pub(crate) control: PtyControl,
    pub(crate) reader: Box<dyn Read + Send>,
    pub(crate) writer: Box<dyn Write + Send>,
    pub(crate) child: Box<dyn Child + Send + Sync>,
}

pub(crate) fn io_error(error: impl std::fmt::Display) -> AppError {
    AppError::Internal(format!("Interactive terminal I/O failed: {error}"))
}

pub(crate) fn size(value: TerminalSize) -> PtySize {
    PtySize {
        rows: value.rows,
        cols: value.cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

impl PtyControl {
    pub(crate) fn resize(&self, value: TerminalSize) -> AppResult<()> {
        self.master
            .resize(size(value.validate()?))
            .map_err(io_error)
    }

    pub(crate) fn signal(&mut self, signal: TerminalSignal) -> AppResult<()> {
        #[cfg(unix)]
        {
            let signal = match signal {
                TerminalSignal::Stop => rustix::process::Signal::TERM,
                TerminalSignal::Kill => rustix::process::Signal::KILL,
            };
            let foreground = self
                .master
                .process_group_leader()
                .and_then(rustix::process::Pid::from_raw);
            let discovered = self.tree.group.map(super::pty_groups::groups).transpose();
            let mut groups = vec![foreground, self.tree.group];
            if let Ok(Some(found)) = &discovered {
                groups.extend(found.iter().copied().map(Some));
            }
            let groups: std::collections::HashSet<_> = groups.into_iter().flatten().collect();
            for group in groups {
                match rustix::process::kill_process_group(group, signal) {
                    Ok(()) | Err(rustix::io::Errno::SRCH) => {}
                    Err(error) => return Err(io_error(error)),
                }
            }
            discovered.map_err(io_error)?;
        }
        #[cfg(windows)]
        {
            match signal {
                TerminalSignal::Stop | TerminalSignal::Kill => {
                    self.tree.kill("interactive terminal")
                }
            }
            self.killer.kill().map_err(io_error)?;
        }
        Ok(())
    }
}

impl Drop for PtyControl {
    fn drop(&mut self) {
        if let Err(error) = self.signal(TerminalSignal::Kill) {
            tracing::error!(%error, "Failed to terminate interactive terminal process group");
        }
        if let Err(error) = self.killer.kill() {
            if error.kind() != std::io::ErrorKind::InvalidInput {
                tracing::debug!(%error, "Terminal leader already ended during cleanup");
            }
        }
    }
}

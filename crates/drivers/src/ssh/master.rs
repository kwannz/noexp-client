//! 职责：确认 OpenSSH 共享主连接的实际身份与退出完成。
//! 边界与依赖：通过统一进程边界运行 ssh/ps 并记录原生进程身份，不猜测资源已释放。
//! 核心不变量：无法确认主连接结束就返回错误，保留控制 socket 与清理登记。

use crate::process::{self, ProcessSpec, RunLimits};
use kernel::{AppError, AppResult};
use std::path::Path;
use std::time::{Duration, Instant};

const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SocketIdentity {
    device: u64,
    inode: u64,
    changed: (i64, i64),
    created: Option<std::time::SystemTime>,
}

#[derive(Debug)]
pub(super) struct OwnedMaster {
    process: process::identity::ProcessIdentity,
    socket: SocketIdentity,
}

impl OwnedMaster {
    pub(super) async fn capture(
        binary: &str,
        check_args: &[String],
        socket: &Path,
    ) -> AppResult<Option<Self>> {
        let Some(initial_socket) = socket_identity(socket)? else {
            return Ok(None);
        };
        let Some(pid) = running_pid(binary, check_args, socket).await? else {
            return Ok(None);
        };
        let process = match process::identity::ProcessIdentity::capture(pid) {
            Ok(process) => process,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(AppError::Ssh(format!(
                    "Cannot own SSH master process: {error}"
                )))
            }
        };
        if running_pid(binary, check_args, socket).await? != Some(pid)
            || socket_identity(socket)? != Some(initial_socket)
        {
            return Err(AppError::Ssh(
                "SSH master changed while recording its owner".into(),
            ));
        }
        Ok(Some(Self {
            process,
            socket: initial_socket,
        }))
    }

    pub(super) fn is_current(&self, socket: &Path) -> AppResult<bool> {
        Ok(socket_identity(socket)? == Some(self.socket) && self.process.is_running()?)
    }

    pub(super) fn finish_shutdown(&self, socket: &Path) -> AppResult<bool> {
        let forced = self.process.is_running()?;
        if forced {
            // OpenSSH can unlink its endpoint before the owned process exits.
            // A replacement endpoint still fails closed; termination rechecks native identity.
            if socket_identity(socket)?.is_some_and(|identity| identity != self.socket) {
                return Err(AppError::Ssh(
                    "SSH master ownership changed during shutdown".into(),
                ));
            }
            self.process.terminate()?;
        }
        if socket_identity(socket)? == Some(self.socket) {
            std::fs::remove_file(socket)?;
        }
        Ok(forced)
    }
}

#[cfg(unix)]
pub(super) fn socket_identity(socket: &Path) -> AppResult<Option<SocketIdentity>> {
    use std::os::unix::fs::MetadataExt;
    match std::fs::symlink_metadata(socket) {
        Ok(metadata) => Ok(Some(SocketIdentity {
            device: metadata.dev(),
            inode: metadata.ino(),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
            // Some Unix filesystems do not expose birth time; ctime remains required.
            created: metadata.created().ok(),
        })),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(AppError::Ssh(format!(
            "Cannot inspect SSH control socket: {error}"
        ))),
    }
}

#[cfg(not(unix))]
pub(super) fn socket_identity(_socket: &Path) -> AppResult<Option<SocketIdentity>> {
    Err(AppError::Ssh(
        "SSH master ownership is unavailable on this OS".into(),
    ))
}

pub(super) async fn running_pid(
    binary: &str,
    check_args: &[String],
    socket: &Path,
) -> AppResult<Option<u32>> {
    if !socket.exists() {
        return Ok(None);
    }
    let output = process::output(
        ProcessSpec::new(binary).args(check_args),
        RunLimits::new(Some(CLOSE_TIMEOUT)),
    )
    .await
    .map_err(|error| {
        AppError::Ssh(format!(
            "Cannot confirm SSH master before disconnect: {error}"
        ))
    })?;
    if !output.status.success() {
        #[cfg(unix)]
        if let Err(error) = std::os::unix::net::UnixStream::connect(socket) {
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) {
                return Ok(None);
            }
        }
        return Err(AppError::Ssh(format!(
            "Cannot identify SSH master before disconnect: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    String::from_utf8_lossy(&output.stderr)
        .split_once("pid=")
        .and_then(|(_, rest)| rest.split_once(')'))
        .and_then(|(pid, _)| pid.parse::<u32>().ok())
        .filter(|pid| *pid > 0 && i32::try_from(*pid).is_ok())
        .map(Some)
        .ok_or_else(|| AppError::Ssh("SSH did not report its master process ID".into()))
}

pub(super) async fn wait_for_exit(pid: u32) -> AppResult<()> {
    let deadline = Instant::now() + CLOSE_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(AppError::Ssh(format!(
                "SSH master {pid} has not exited; its port forwards may still be active"
            )));
        }
        let output = process::output(
            ProcessSpec::new("ps").args(["-p", &pid.to_string(), "-o", "stat="]),
            RunLimits::new(Some(remaining)),
        )
        .await
        .map_err(|error| AppError::Ssh(format!("Cannot confirm SSH master exit: {error}")))?;
        let state = String::from_utf8_lossy(&output.stdout);
        if state.trim().is_empty() && output.status.code() == Some(1)
            || output.status.success() && state.trim_start().starts_with('Z')
        {
            // Zombies have already closed all descriptors; their parent may reap them later.
            return Ok(());
        }
        if !output.status.success() || state.trim().is_empty() {
            return Err(AppError::Ssh(format!(
                "Cannot read SSH master process state: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

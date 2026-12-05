//! 职责：确认 OpenSSH 共享主连接的实际身份与退出完成。
//! 边界与依赖：只通过统一进程边界运行 ssh/ps，不从控制回执猜测资源已释放。
//! 核心不变量：无法确认主连接结束就返回错误，保留控制 socket 与清理登记。

use crate::process::{self, ProcessSpec, RunLimits};
use kernel::{AppError, AppResult};
use std::path::Path;
use std::time::{Duration, Instant};

const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

#[cfg(unix)]
pub(super) fn socket_identity(socket: &Path) -> AppResult<Option<(u64, u64)>> {
    use std::os::unix::fs::MetadataExt;
    match std::fs::symlink_metadata(socket) {
        Ok(metadata) => Ok(Some((metadata.dev(), metadata.ino()))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(AppError::Ssh(format!(
            "Cannot inspect SSH control socket: {error}"
        ))),
    }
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

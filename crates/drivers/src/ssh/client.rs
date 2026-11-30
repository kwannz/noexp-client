use std::process::Stdio;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio::process::Command;
use tokio::sync::watch;

use kernel::{AppError, AppResult, SshConfigAlias, SshDriver, SshHostConfig, SshHostState, SshRawOutput};

pub const DEFAULT_SSH_TIMEOUT_SECS: u64 = 30;
const SSH_PROBE_TIMEOUT_SECS: u64 = 10;

#[derive(Debug, Clone)]
pub struct SystemSshExecutor {
    binary: String,
    connect_timeout_secs: u64,
}

impl Default for SystemSshExecutor {
    fn default() -> Self {
        Self {
            binary: "/usr/bin/ssh".to_string(),
            connect_timeout_secs: 8,
        }
    }
}

impl SystemSshExecutor {
    fn build_args(&self, host: &SshHostConfig, command: &str) -> Vec<String> {
        vec![
            "-o".to_string(),
            "BatchMode=yes".to_string(),
            "-o".to_string(),
            format!("ConnectTimeout={}", self.connect_timeout_secs),
            "--".to_string(),
            host.alias.clone(),
            command.to_string(),
        ]
    }
}

#[async_trait]
impl SshDriver for SystemSshExecutor {
    fn list_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>> {
        Ok(Vec::new())
    }

    async fn check_state(&self, _host: &SshHostConfig) -> AppResult<SshHostState> {
        Ok(if cfg!(windows) {
            SshHostState::DirectAvailable
        } else {
            SshHostState::Disconnected
        })
    }

    async fn connect(&self, host: &SshHostConfig) -> AppResult<SshHostState> {
        let out = self
            .run_command(
                host,
                "echo noexp_ssh_ok",
                Duration::from_secs(SSH_PROBE_TIMEOUT_SECS),
                None,
            )
            .await?;
        if out.exit_code == 0 {
            Ok(if cfg!(windows) {
                SshHostState::DirectAvailable
            } else {
                SshHostState::Connected
            })
        } else {
            let detail = if !out.stderr.trim().is_empty() {
                out.stderr.trim().to_string()
            } else {
                format!("exit code {}", out.exit_code)
            };
            Err(AppError::Ssh(format!(
                "SSH connection test failed for {}: {detail}",
                host.alias
            )))
        }
    }

    async fn disconnect(&self, _host: &SshHostConfig) -> AppResult<()> {
        Ok(())
    }

    async fn run_command(
        &self,
        host: &SshHostConfig,
        command: &str,
        timeout: Duration,
        mut cancel_rx: Option<watch::Receiver<bool>>,
    ) -> AppResult<SshRawOutput> {
        if host.alias.trim().is_empty() || host.alias.trim().starts_with('-') {
            return Err(AppError::InvalidInput(
                "Invalid OpenSSH host alias".to_string(),
            ));
        }
        let args = self.build_args(host, command);
        let started = Instant::now();

        let child = Command::new(&self.binary)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|err| {
                AppError::Ssh(format!(
                    "Failed to launch SSH binary '{}': {err}",
                    self.binary
                ))
            })?;

        let wait_fut = child.wait_with_output();
        let output = if let Some(ref mut rx) = cancel_rx {
            tokio::select! {
                res = tokio::time::timeout(timeout, wait_fut) => {
                    res.map_err(|_| AppError::Ssh(format!("SSH command timed out after {}ms on {}", timeout.as_millis(), host.alias)))?
                        .map_err(|err| AppError::Ssh(format!("SSH process wait failed: {err}")))?
                }
                _ = async {
                    while !*rx.borrow() {
                        if rx.changed().await.is_err() {
                            std::future::pending::<()>().await;
                        }
                    }
                } => {
                    return Err(AppError::Cancelled("SSH command cancelled".to_string()));
                }
            }
        } else {
            tokio::time::timeout(timeout, wait_fut)
                .await
                .map_err(|_| {
                    AppError::Ssh(format!(
                        "SSH command timed out after {}ms on {}",
                        timeout.as_millis(),
                        host.alias
                    ))
                })?
                .map_err(|err| AppError::Ssh(format!("SSH process wait failed: {err}")))?
        };

        let duration_ms = started.elapsed().as_millis() as u64;
        let exit_code = output.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

        Ok(SshRawOutput {
            exit_code,
            stdout,
            stderr,
            duration_ms,
        })
    }
}

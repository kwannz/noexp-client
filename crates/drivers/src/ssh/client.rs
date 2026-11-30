use std::process::Stdio;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio::process::Command;

use kernel::{AppError, AppResult, SshDriver, SshProfile, SshRawOutput};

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
    fn build_args(&self, profile: &SshProfile, command: &str) -> Vec<String> {
        let mut args = vec![
            "-o".to_string(),
            "BatchMode=yes".to_string(),
            "-o".to_string(),
            format!("ConnectTimeout={}", self.connect_timeout_secs),
            "-o".to_string(),
            "StrictHostKeyChecking=accept-new".to_string(),
            "-p".to_string(),
            profile.port.to_string(),
        ];

        if let Some(identity) = profile
            .identity_file
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            args.push("-i".to_string());
            args.push(expand_tilde(identity));
        }

        args.push(format!("{}@{}", profile.username, profile.host));
        args.push(command.to_string());
        args
    }
}

fn expand_tilde(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return format!("{home}/{rest}");
        }
    }
    path.to_string()
}

#[async_trait]
impl SshDriver for SystemSshExecutor {
    async fn test_connection(&self, profile: &SshProfile) -> AppResult<()> {
        let out = self
            .run_command(
                profile,
                "echo noexp_ssh_ok",
                Duration::from_secs(SSH_PROBE_TIMEOUT_SECS),
            )
            .await?;
        if out.exit_code == 0 {
            Ok(())
        } else {
            let detail = if !out.stderr.trim().is_empty() {
                out.stderr.trim().to_string()
            } else {
                format!("exit code {}", out.exit_code)
            };
            Err(AppError::Ssh(format!(
                "SSH connection test failed for {}@{}: {detail}",
                profile.username, profile.host
            )))
        }
    }

    async fn run_command(
        &self,
        profile: &SshProfile,
        command: &str,
        timeout: Duration,
    ) -> AppResult<SshRawOutput> {
        let args = self.build_args(profile, command);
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

        let output = tokio::time::timeout(timeout, child.wait_with_output())
            .await
            .map_err(|_| {
                AppError::Ssh(format!(
                    "SSH command timed out after {}ms on {}",
                    timeout.as_millis(),
                    profile.host
                ))
            })?
            .map_err(|err| AppError::Ssh(format!("SSH process wait failed: {err}")))?;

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

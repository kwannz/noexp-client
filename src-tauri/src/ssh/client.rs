use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use chrono::Utc;
use tokio::process::Command;
use uuid::Uuid;

use crate::context::{offload_large_output, DEFAULT_OFFLOAD_INLINE_CHARS};
use crate::error::{AppError, AppResult};
use crate::models::{OffloadedRef, SshExecResult, SshProfile, SshStatus};
use crate::storage::SqliteStore;

pub const DEFAULT_SSH_TIMEOUT_SECS: u64 = 30;
const SSH_PROBE_TIMEOUT_SECS: u64 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshRawOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    pub duration_ms: u64,
}

#[async_trait]
pub trait SshExecutor: Send + Sync {
    async fn test_connection(&self, profile: &SshProfile) -> AppResult<()>;

    async fn run_command(
        &self,
        profile: &SshProfile,
        command: &str,
        timeout: Duration,
    ) -> AppResult<SshRawOutput>;
}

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
    pub fn with_binary(binary: impl Into<String>, connect_timeout_secs: u64) -> Self {
        Self {
            binary: binary.into(),
            connect_timeout_secs: connect_timeout_secs.max(1),
        }
    }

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
impl SshExecutor for SystemSshExecutor {
    async fn test_connection(&self, profile: &SshProfile) -> AppResult<()> {
        let out = self
            .run_command(
                profile,
                "echo prism_ssh_ok",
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

/// Deterministic in-memory `SshExecutor` for unit and integration tests.
#[derive(Clone, Default)]
pub struct MockSshExecutor {
    state: Arc<Mutex<MockSshState>>,
}

#[derive(Default)]
struct MockSshState {
    probe_error: Option<String>,
    next_output: Option<SshRawOutput>,
    recorded_commands: Vec<(String, String)>,
}

impl MockSshExecutor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_probe_error(&self, err: Option<String>) {
        if let Ok(mut guard) = self.state.lock() {
            guard.probe_error = err;
        }
    }

    pub fn set_next_output(&self, output: SshRawOutput) {
        if let Ok(mut guard) = self.state.lock() {
            guard.next_output = Some(output);
        }
    }

    pub fn recorded_commands(&self) -> Vec<(String, String)> {
        self.state
            .lock()
            .map(|g| g.recorded_commands.clone())
            .unwrap_or_default()
    }
}

#[async_trait]
impl SshExecutor for MockSshExecutor {
    async fn test_connection(&self, profile: &SshProfile) -> AppResult<()> {
        let probe_error = self
            .state
            .lock()
            .map_err(|e| AppError::Ssh(format!("Mock SSH lock poisoned: {e}")))?
            .probe_error
            .clone();
        match probe_error {
            Some(msg) => Err(AppError::Ssh(format!(
                "Mock SSH connection error for {}: {msg}",
                profile.host
            ))),
            None => Ok(()),
        }
    }

    async fn run_command(
        &self,
        profile: &SshProfile,
        command: &str,
        _timeout: Duration,
    ) -> AppResult<SshRawOutput> {
        let mut guard = self
            .state
            .lock()
            .map_err(|e| AppError::Ssh(format!("Mock SSH lock poisoned: {e}")))?;
        guard
            .recorded_commands
            .push((profile.host.clone(), command.to_string()));
        if let Some(output) = guard.next_output.take() {
            return Ok(output);
        }
        Ok(SshRawOutput {
            exit_code: 0,
            stdout: format!("mock-ssh({})> {command}\nok\n", profile.host),
            stderr: String::new(),
            duration_ms: 12,
        })
    }
}

#[derive(Clone)]
pub struct SshManager {
    store: Arc<SqliteStore>,
    executor: Arc<dyn SshExecutor>,
    command_timeout: Duration,
}

impl SshManager {
    pub fn new(store: Arc<SqliteStore>, executor: Arc<dyn SshExecutor>) -> Self {
        Self {
            store,
            executor,
            command_timeout: Duration::from_secs(DEFAULT_SSH_TIMEOUT_SECS),
        }
    }

    pub fn with_system_ssh(store: Arc<SqliteStore>) -> Self {
        Self::new(store, Arc::new(SystemSshExecutor::default()))
    }

    pub fn list_profiles(&self) -> AppResult<Vec<SshProfile>> {
        self.store.list_ssh_profiles()
    }

    pub fn get_profile(&self, profile_id: &str) -> AppResult<SshProfile> {
        self.store.get_ssh_profile(profile_id)
    }

    pub fn save_profile(&self, profile: &SshProfile) -> AppResult<SshProfile> {
        self.store.save_ssh_profile(profile)
    }

    pub fn delete_profile(&self, profile_id: &str) -> AppResult<bool> {
        self.store.delete_ssh_profile(profile_id)
    }

    pub async fn connect_profile(
        &self,
        profile_id: &str,
        read_only_mode: bool,
    ) -> AppResult<SshProfile> {
        let profile = self.store.get_ssh_profile(profile_id)?;
        match self.executor.test_connection(&profile).await {
            Ok(()) => {
                let target_status = if read_only_mode {
                    SshStatus::Readonly
                } else {
                    SshStatus::Connected
                };
                self.store.update_ssh_profile_status(
                    profile_id,
                    target_status,
                    Some(read_only_mode),
                    None,
                )
            }
            Err(err) => {
                let msg = err.to_string();
                let _ = self.store.update_ssh_profile_status(
                    profile_id,
                    SshStatus::Error,
                    Some(read_only_mode),
                    Some(&msg),
                );
                Err(err)
            }
        }
    }

    pub fn disconnect_profile(&self, profile_id: &str) -> AppResult<SshProfile> {
        self.store
            .update_ssh_profile_status(profile_id, SshStatus::Disconnected, None, None)
    }

    /// Executes a command over SSH and automatically offloads oversized stdout/stderr
    /// into SQLite `offloaded_refs` so large logs never bloat active LLM context.
    pub async fn execute_command(
        &self,
        profile_id: &str,
        command: &str,
        max_inline_chars: usize,
    ) -> AppResult<SshExecResult> {
        let clean_cmd = command.trim();
        if clean_cmd.is_empty() {
            return Err(AppError::InvalidInput(
                "SSH command cannot be empty".to_string(),
            ));
        }
        let profile = self.store.get_ssh_profile(profile_id)?;
        let raw = self
            .executor
            .run_command(&profile, clean_cmd, self.command_timeout)
            .await?;

        let limit = if max_inline_chars > 0 {
            max_inline_chars
        } else {
            DEFAULT_OFFLOAD_INLINE_CHARS
        };

        let stdout_chars = raw.stdout.chars().count();
        let stderr_chars = raw.stderr.chars().count();

        let (final_stdout, final_stderr, offloaded_ref_id) =
            if stdout_chars > limit || stderr_chars > limit {
                let short_id: String = Uuid::new_v4().to_string().chars().take(8).collect();
                let ref_id = format!("ref_ssh_{short_id}");

                let mut full_payload = String::new();
                if !raw.stdout.is_empty() {
                    full_payload.push_str("=== STDOUT ===\n");
                    full_payload.push_str(&raw.stdout);
                }
                if !raw.stderr.is_empty() {
                    if !full_payload.is_empty() {
                        full_payload.push_str("\n\n");
                    }
                    full_payload.push_str("=== STDERR ===\n");
                    full_payload.push_str(&raw.stderr);
                }

                let (inline_stdout, _) = offload_large_output(&ref_id, &raw.stdout, limit);
                let (inline_stderr, _) = offload_large_output(&ref_id, &raw.stderr, limit);
                let preview = if !inline_stdout.is_empty() {
                    inline_stdout.chars().take(240).collect()
                } else {
                    inline_stderr.chars().take(240).collect()
                };

                let total_chars = full_payload.chars().count();
                let entry = OffloadedRef {
                    ref_id: ref_id.clone(),
                    source: format!("ssh:{}@{}: {}", profile.username, profile.host, clean_cmd),
                    preview,
                    content: full_payload,
                    total_chars,
                    created_at: Utc::now().to_rfc3339(),
                };
                let _ = self.store.save_offloaded_ref(&entry)?;
                (inline_stdout, inline_stderr, Some(ref_id))
            } else {
                (raw.stdout, raw.stderr, None)
            };

        Ok(SshExecResult {
            profile_id: profile.id,
            host: profile.host,
            command: clean_cmd.to_string(),
            exit_code: raw.exit_code,
            stdout: final_stdout,
            stderr: final_stderr,
            offloaded_ref_id,
            duration_ms: raw.duration_ms,
        })
    }
}

use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use uuid::Uuid;

use kernel::{
    offload_large_output, AppError, AppResult, OffloadedRef, SshDriver, SshExecResult, SshProfile,
    SshStatus, Store, DEFAULT_OFFLOAD_INLINE_CHARS,
};

pub const DEFAULT_SSH_TIMEOUT_SECS: u64 = 30;

#[derive(Clone)]
pub struct SshManager {
    store: Arc<dyn Store>,
    executor: Arc<dyn SshDriver>,
    command_timeout: Duration,
}

impl SshManager {
    pub fn new(store: Arc<dyn Store>, executor: Arc<dyn SshDriver>) -> Self {
        Self {
            store,
            executor,
            command_timeout: Duration::from_secs(DEFAULT_SSH_TIMEOUT_SECS),
        }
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
                if let Err(status_err) = self.store.update_ssh_profile_status(
                    profile_id,
                    SshStatus::Error,
                    Some(read_only_mode),
                    Some(&msg),
                ) {
                    tracing::warn!(
                        code = "SSH-010",
                        profile_id = %profile_id,
                        error = %status_err,
                        "Failed to persist SSH connection error status"
                    );
                }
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
        self.execute_command_for_conversation(None, profile_id, command, max_inline_chars)
            .await
    }

    pub async fn execute_command_for_conversation(
        &self,
        conversation_id: Option<&str>,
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
                self.store
                    .save_offloaded_ref_for_conversation(conversation_id, &entry)?;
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


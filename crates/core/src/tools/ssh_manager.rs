use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use tokio::sync::watch;
use uuid::Uuid;

use crate::context::offload_large_output;
use kernel::{
    AppError, AppResult, OffloadedRef, SshConfigAlias, SshDriver, SshExecResult, SshHostConfig,
    SshHostState, SshHostSummary, Store, DEFAULT_OFFLOAD_INLINE_CHARS,
};

pub const DEFAULT_SSH_TIMEOUT_SECS: u64 = 30;
pub const SSH_CANCELLED_REMOTE_NOTICE: &str =
    "Stopped waiting for SSH command; the remote command may still be running (已停止等待，远端命令可能仍在运行)";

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

    pub fn list_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>> {
        self.executor.list_config_aliases()
    }

    async fn build_summary(
        &self,
        cfg: SshHostConfig,
        last_error: Option<String>,
    ) -> SshHostSummary {
        let state = match self.executor.check_state(&cfg).await {
            Ok(s) => s,
            Err(err) => {
                tracing::warn!(
                    code = "SSH-011",
                    alias = %cfg.alias,
                    error = %err,
                    "Failed to query live SSH host state"
                );
                SshHostState::Disconnected
            }
        };
        SshHostSummary {
            id: cfg.id,
            alias: cfg.alias,
            label: cfg.label,
            read_only_mode: cfg.read_only_mode,
            state,
            last_error,
            updated_at: cfg.updated_at,
        }
    }

    pub async fn list_profiles(&self) -> AppResult<Vec<SshHostSummary>> {
        let hosts = self.store.list_ssh_profiles()?;
        let mut out = Vec::with_capacity(hosts.len());
        for cfg in hosts {
            out.push(self.build_summary(cfg, None).await);
        }
        Ok(out)
    }

    pub async fn get_profile(&self, profile_id: &str) -> AppResult<SshHostSummary> {
        let cfg = self.store.get_ssh_profile(profile_id)?;
        Ok(self.build_summary(cfg, None).await)
    }

    pub async fn save_profile(&self, profile: &SshHostConfig) -> AppResult<SshHostSummary> {
        let alias = profile.alias.trim();
        if alias.is_empty()
            || alias.starts_with('-')
            || alias.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(AppError::InvalidInput(format!(
                "Invalid OpenSSH host alias '{alias}'"
            )));
        }
        let saved = self.store.save_ssh_profile(profile)?;
        Ok(self.build_summary(saved, None).await)
    }

    pub fn delete_profile(&self, profile_id: &str) -> AppResult<bool> {
        self.store.delete_ssh_profile(profile_id)
    }

    pub async fn connect_profile(
        &self,
        profile_id: &str,
        read_only_mode: bool,
    ) -> AppResult<SshHostSummary> {
        let mut cfg = self.store.get_ssh_profile(profile_id)?;
        if cfg.read_only_mode != read_only_mode {
            cfg.read_only_mode = read_only_mode;
            cfg = self.store.save_ssh_profile(&cfg)?;
        }
        let state = self.executor.connect(&cfg).await?;
        Ok(SshHostSummary {
            id: cfg.id,
            alias: cfg.alias,
            label: cfg.label,
            read_only_mode: cfg.read_only_mode,
            state,
            last_error: None,
            updated_at: cfg.updated_at,
        })
    }

    pub async fn disconnect_profile(&self, profile_id: &str) -> AppResult<SshHostSummary> {
        let cfg = self.store.get_ssh_profile(profile_id)?;
        self.executor.disconnect(&cfg).await?;
        Ok(self.build_summary(cfg, None).await)
    }

    /// Executes a command over SSH and automatically offloads oversized stdout/stderr
    /// into SQLite `offloaded_refs` so large logs never bloat active LLM context.
    pub async fn execute_command(
        &self,
        profile_id: &str,
        command: &str,
        max_inline_chars: usize,
    ) -> AppResult<SshExecResult> {
        self.execute_command_for_conversation(None, profile_id, command, max_inline_chars, None)
            .await
    }

    pub async fn execute_command_for_conversation(
        &self,
        conversation_id: Option<&str>,
        profile_id: &str,
        command: &str,
        max_inline_chars: usize,
        cancel_rx: Option<watch::Receiver<bool>>,
    ) -> AppResult<SshExecResult> {
        let clean_cmd = command.trim();
        if clean_cmd.is_empty() {
            return Err(AppError::InvalidInput(
                "SSH command cannot be empty".to_string(),
            ));
        }
        let host = self.store.get_ssh_profile(profile_id)?;
        let raw = self
            .executor
            .run_command(&host, clean_cmd, self.command_timeout, cancel_rx)
            .await
            .map_err(|err| match err {
                AppError::Cancelled(msg) => {
                    if msg.contains("远端命令可能仍在运行") || msg.contains("may still be running") {
                        AppError::Cancelled(msg)
                    } else {
                        AppError::Cancelled(format!(
                            "{SSH_CANCELLED_REMOTE_NOTICE} [host: {}]",
                            host.alias
                        ))
                    }
                }
                other => other,
            })?;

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
                    source: format!("ssh:{}: {}", host.alias, clean_cmd),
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
            profile_id: host.id,
            host: host.alias,
            command: clean_cmd.to_string(),
            exit_code: raw.exit_code,
            stdout: final_stdout,
            stderr: final_stderr,
            offloaded_ref_id,
            duration_ms: raw.duration_ms,
        })
    }
}

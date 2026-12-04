use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use tokio::sync::watch;
use uuid::Uuid;

use crate::context::store_large_output;
use crate::tools::backoff::exponential_backoff;
#[path = "ssh_remote.rs"]
mod remote;
use crate::tools::ssh_reconnect::{
    SshConnectionState, SshRuntimeRegistry, SSH_RECONNECTING_ERROR_MESSAGE,
    SSH_RECONNECT_BASE_BACKOFF, SSH_RECONNECT_MAX_BACKOFF, SSH_RECONNECT_MAX_DURATION,
};
use kernel::{
    AppError, AppResult, ErrorClass, EventSink, RunEvent, SshConfigAlias, SshDriver, SshHostConfig,
    SshHostState, SshHostSummary, SshPortForward, Store, StoredOutput,
    DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};
pub use remote::{SshRemoteFile, SshRemoteListing};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct SshExecResult {
    pub profile_id: String,
    pub host: String,
    pub command: String,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
    #[serde(alias = "offloadedRefId")]
    pub stored_output_id: Option<String>,
    #[ts(type = "number")]
    pub duration_ms: u64,
}

pub const DEFAULT_SSH_TIMEOUT_SECS: u64 = 30;
/// M13 #5: how long a live probe of one host is reused on the Send hot path.
pub(crate) const SSH_PROBE_CACHE_TTL: Duration = Duration::from_secs(30);
pub const SSH_CANCELLED_REMOTE_NOTICE: &str =
    "Stopped waiting for SSH command; the remote command may still be running (已停止等待，远端命令可能仍在运行)";
/// Text the OpenSSH driver puts in a cancel error once it confirmed the remote group stopped.
const SSH_REMOTE_STOPPED_MARKER: &str = "remote command was stopped";

/// Whether a cancelled SSH command may have left its remote process running (SSH-01): true
/// unless the driver confirmed it stopped the remote process group.
pub fn ssh_cancel_left_remote_running(cancel_message: &str) -> bool {
    !cancel_message.contains(SSH_REMOTE_STOPPED_MARKER)
}

/// One live `check_state` result. It is reused only while it is younger than
/// `SSH_PROBE_CACHE_TTL` and the host still has the alias and runtime connection state it had
/// when probed, so profile edits and connection changes never need an invalidation call.
#[derive(Debug, Clone)]
struct SshProbeRecord {
    captured_at: Instant,
    alias: String,
    runtime: SshConnectionState,
    state: SshHostState,
}

#[derive(Clone)]
pub struct SshManager {
    store: Arc<dyn Store>,
    executor: Arc<dyn SshDriver>,
    command_timeout: Duration,
    probe_cache: Arc<Mutex<HashMap<String, SshProbeRecord>>>,
    runtime: Arc<SshRuntimeRegistry>,
    status_sink: Option<Arc<dyn EventSink>>,
    reconnect_base_backoff: Duration,
    reconnect_max_backoff: Duration,
    reconnect_max_duration: Duration,
}

impl SshManager {
    pub fn new(store: Arc<dyn Store>, executor: Arc<dyn SshDriver>) -> Self {
        Self {
            store,
            executor,
            command_timeout: Duration::from_secs(DEFAULT_SSH_TIMEOUT_SECS),
            probe_cache: Arc::new(Mutex::new(HashMap::new())),
            runtime: Arc::new(SshRuntimeRegistry::new()),
            status_sink: None,
            reconnect_base_backoff: SSH_RECONNECT_BASE_BACKOFF,
            reconnect_max_backoff: SSH_RECONNECT_MAX_BACKOFF,
            reconnect_max_duration: SSH_RECONNECT_MAX_DURATION,
        }
    }

    pub fn with_status_sink(mut self, sink: Arc<dyn EventSink>) -> Self {
        self.status_sink = Some(sink);
        self
    }

    // integration-test-hook: crates/core/src/tools/ssh_manager.rs
    #[cfg(test)]
    fn with_reconnect_timing(
        mut self,
        base: Duration,
        max_backoff: Duration,
        max_duration: Duration,
    ) -> Self {
        self.reconnect_base_backoff = base;
        self.reconnect_max_backoff = max_backoff;
        self.reconnect_max_duration = max_duration;
        self
    }

    fn emit_summary(&self, summary: &SshHostSummary) {
        if let Some(ref sink) = self.status_sink {
            sink.emit(RunEvent::SshStatusUpdated(summary.clone()));
        }
    }

    fn summary_from_runtime(
        &self,
        cfg: &SshHostConfig,
        override_state: Option<SshHostState>,
        override_err: Option<String>,
    ) -> SshHostSummary {
        let snap = self.runtime.snapshot(&cfg.id);
        let state = match override_state {
            Some(s) => s,
            None => snap.state.to_host_state(),
        };
        let (reconnect_attempt, reconnect_since) = snap.state.reconnect_meta();
        let last_error = match override_err {
            Some(e) => Some(e),
            None => snap.last_error,
        };
        SshHostSummary {
            id: cfg.id.clone(),
            alias: cfg.alias.clone(),
            label: cfg.label.clone(),
            read_only_mode: cfg.read_only_mode,
            state,
            last_error,
            updated_at: cfg.updated_at.clone(),
            remote_dir: cfg.remote_dir.clone(),
            forwards: snap.forwards,
            reconnect_attempt,
            reconnect_since,
        }
    }

    fn trigger_reconnect(&self, host: SshHostConfig) {
        let since = Utc::now().to_rfc3339();
        let Some(mut cancel_rx) = self.runtime.begin_reconnecting(&host.id, since.clone()) else {
            return;
        };
        tracing::warn!(
            module = "SSH",
            code = "SSH-024",
            profile_id = %host.id,
            alias = %host.alias,
            since = %since,
            "OpenSSH ControlMaster lost; starting exponential-backoff auto-reconnect"
        );
        self.emit_summary(&self.summary_from_runtime(&host, None, None));

        let mgr = self.clone();
        tokio::spawn(async move {
            let started = Instant::now();
            let mut attempt: u32 = 1;
            loop {
                let delay = exponential_backoff(
                    attempt,
                    mgr.reconnect_base_backoff,
                    mgr.reconnect_max_backoff,
                );
                let cancelled = tokio::select! {
                    biased;
                    _ = async {
                        while !*cancel_rx.borrow() {
                            if cancel_rx.changed().await.is_err() {
                                std::future::pending::<()>().await;
                            }
                        }
                    } => true,
                    _ = tokio::time::sleep(delay) => false,
                };
                if cancelled || *cancel_rx.borrow() {
                    return;
                }

                match mgr.executor.connect(&host).await {
                    Ok(live_state) => {
                        let prior_forwards = mgr.runtime.mark_connected(&host.id);
                        let restored = mgr.restore_forwards(&host, prior_forwards).await;
                        mgr.runtime.replace_forwards(&host.id, restored);
                        tracing::info!(
                            module = "SSH",
                            code = "SSH-026",
                            profile_id = %host.id,
                            alias = %host.alias,
                            attempt,
                            "OpenSSH ControlMaster reconnected and restored active port forwards"
                        );
                        mgr.emit_summary(&mgr.summary_from_runtime(&host, Some(live_state), None));
                        return;
                    }
                    Err(err) => {
                        let elapsed = started.elapsed();
                        let err_msg =
                            format!("{SSH_RECONNECTING_ERROR_MESSAGE} (attempt {attempt}: {err})");
                        tracing::warn!(
                            module = "SSH",
                            code = "SSH-027",
                            profile_id = %host.id,
                            alias = %host.alias,
                            attempt,
                            elapsed_secs = elapsed.as_secs(),
                            error = %err,
                            "OpenSSH auto-reconnect attempt failed"
                        );
                        if elapsed >= mgr.reconnect_max_duration {
                            let reason = format!(
                                "SSH auto-reconnect stopped after {} consecutive failures over {}s (last error: {err}). Click Connect to retry manually.",
                                attempt,
                                elapsed.as_secs()
                            );
                            mgr.runtime.mark_failed(&host.id, reason);
                            mgr.emit_summary(&mgr.summary_from_runtime(&host, None, None));
                            return;
                        }
                        attempt = attempt.saturating_add(1);
                        mgr.runtime
                            .update_reconnect_attempt(&host.id, attempt, err_msg);
                        mgr.emit_summary(&mgr.summary_from_runtime(&host, None, None));
                    }
                }
            }
        });
    }

    async fn restore_forwards(
        &self,
        host: &SshHostConfig,
        forwards: Vec<SshPortForward>,
    ) -> Vec<SshPortForward> {
        let mut restored = Vec::with_capacity(forwards.len());
        for fwd in forwards {
            match self
                .executor
                .forward_port(host, fwd.local_port, fwd.remote_port)
                .await
            {
                Ok(active) => restored.push(active),
                Err(err) => {
                    tracing::warn!(
                        module = "SSH",
                        code = "SSH-025",
                        alias = %host.alias,
                        local_port = fwd.local_port,
                        remote_port = fwd.remote_port,
                        error = %err,
                        "Failed to restore SSH port forward after reconnect"
                    );
                }
            }
        }
        restored
    }

    fn probe_records(&self) -> std::sync::MutexGuard<'_, HashMap<String, SshProbeRecord>> {
        self.probe_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn fresh_probe(
        &self,
        cfg: &SshHostConfig,
        runtime: &SshConnectionState,
    ) -> Option<SshHostState> {
        self.probe_records().get(&cfg.id).and_then(|record| {
            (record.captured_at.elapsed() < SSH_PROBE_CACHE_TTL
                && record.alias == cfg.alias
                && &record.runtime == runtime)
                .then_some(record.state)
        })
    }

    pub fn list_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>> {
        self.executor.list_config_aliases()
    }

    /// Address and `known_hosts` file OpenSSH checks for `alias`, used by host key trust.
    pub async fn host_key_target(
        &self,
        alias: &str,
    ) -> AppResult<(String, u16, std::path::PathBuf)> {
        self.executor.host_key_target(alias).await
    }

    /// Summarises one host. `reuse_probe` lets the hot path take a fresh recorded probe instead
    /// of running `check_state`; every live probe is recorded for later reuse.
    async fn build_summary(
        &self,
        cfg: SshHostConfig,
        last_error: Option<String>,
        reuse_probe: bool,
    ) -> SshHostSummary {
        let snap = self.runtime.snapshot(&cfg.id);
        if matches!(
            snap.state,
            SshConnectionState::Connecting
                | SshConnectionState::Reconnecting { .. }
                | SshConnectionState::Failed { .. }
        ) {
            return self.summary_from_runtime(&cfg, None, last_error);
        }

        if let Some(probed) = reuse_probe
            .then(|| self.fresh_probe(&cfg, &snap.state))
            .flatten()
        {
            return self.summary_from_runtime(&cfg, Some(probed), last_error);
        }
        let probed = match self.executor.check_state(&cfg).await {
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

        if snap.state == SshConnectionState::Connected && probed == SshHostState::Disconnected {
            self.trigger_reconnect(cfg.clone());
            return self.summary_from_runtime(&cfg, None, last_error);
        }
        // With no live master, a host the user disconnected reads Stopped rather than offline.
        let probed = match (&snap.state, probed) {
            (SshConnectionState::Stopped, SshHostState::Disconnected) => SshHostState::Stopped,
            (_, live) => live,
        };

        self.probe_records().insert(
            cfg.id.clone(),
            SshProbeRecord {
                captured_at: Instant::now(),
                alias: cfg.alias.clone(),
                runtime: snap.state,
                state: probed,
            },
        );
        self.summary_from_runtime(&cfg, Some(probed), last_error)
    }

    pub async fn list_profiles(&self) -> AppResult<Vec<SshHostSummary>> {
        self.summarise_profiles(false).await
    }

    /// M13 #5: hot-path listing. Profiles are read from SQLite every time; a host is probed
    /// again only when its recorded probe is older than 30s or its alias or runtime connection
    /// state changed since. Zero configured hosts means zero probes.
    #[cfg(test)]
    pub(crate) async fn probe_profiles_cached(&self) -> AppResult<Vec<SshHostSummary>> {
        self.summarise_profiles(true).await
    }

    async fn summarise_profiles(&self, reuse_probe: bool) -> AppResult<Vec<SshHostSummary>> {
        let hosts = self.store.list_ssh_profiles()?;
        self.probe_records()
            .retain(|id, _| hosts.iter().any(|h| &h.id == id));
        let mut out = Vec::with_capacity(hosts.len());
        for cfg in hosts {
            out.push(self.build_summary(cfg, None, reuse_probe).await);
        }
        Ok(out)
    }

    pub async fn get_profile(&self, profile_id: &str) -> AppResult<SshHostSummary> {
        let cfg = self.store.get_ssh_profile(profile_id)?;
        Ok(self.build_summary(cfg, None, false).await)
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
        // The remote working directory changes only through `set_remote_dir`, which checks it.
        let mut profile = profile.clone();
        profile.remote_dir = self
            .store
            .list_ssh_profiles()?
            .into_iter()
            .find(|h| h.id == profile.id)
            .and_then(|h| h.remote_dir);
        let saved = self.store.save_ssh_profile(&profile)?;
        Ok(self.build_summary(saved, None, false).await)
    }

    pub fn delete_profile(&self, profile_id: &str) -> AppResult<bool> {
        self.runtime.remove_host(profile_id);
        let deleted = self.store.delete_ssh_profile(profile_id)?;
        Ok(deleted)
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
        self.runtime.mark_connecting(&cfg.id);
        self.emit_summary(&self.summary_from_runtime(&cfg, None, None));

        match self.executor.connect(&cfg).await {
            Ok(state) => {
                let prior_forwards = self.runtime.mark_connected(&cfg.id);
                if !prior_forwards.is_empty() {
                    let restored = self.restore_forwards(&cfg, prior_forwards).await;
                    self.runtime.replace_forwards(&cfg.id, restored);
                }
                let summary = self.summary_from_runtime(&cfg, Some(state), None);
                self.emit_summary(&summary);
                Ok(summary)
            }
            Err(err) => {
                self.runtime.mark_failed(&cfg.id, err.to_string());
                let summary = self.summary_from_runtime(&cfg, None, Some(err.to_string()));
                self.emit_summary(&summary);
                Err(err)
            }
        }
    }

    pub async fn disconnect_profile(&self, profile_id: &str) -> AppResult<SshHostSummary> {
        let cfg = self.store.get_ssh_profile(profile_id)?;
        self.runtime.mark_stopped(&cfg.id);
        // A disconnect that closed the host but could not confirm its remote commands stopped
        // still reports the stopped host, with the warning, before returning the error.
        let result = self.executor.disconnect(&cfg).await;
        self.probe_records().remove(&cfg.id);
        let warning = result.as_ref().err().map(ToString::to_string);
        let summary = self.summary_from_runtime(&cfg, Some(SshHostState::Stopped), warning);
        self.emit_summary(&summary);
        result.map(|()| summary)
    }

    /// Adds a local port forward (`ssh -O forward -L <local>:localhost:<remote> <alias>`)
    /// reusing the existing ControlMaster connection and recording it on the host state (R12).
    pub async fn add_port_forward(
        &self,
        profile_id: &str,
        local_port: u16,
        remote_port: u16,
    ) -> AppResult<SshHostSummary> {
        let host = self.store.get_ssh_profile(profile_id)?;
        let snap = self.runtime.snapshot(&host.id);
        if snap.state.is_reconnecting() {
            return Err(AppError::coded(
                "SSH-024",
                ErrorClass::Transient,
                format!("{SSH_RECONNECTING_ERROR_MESSAGE} (host={})", host.alias),
            ));
        }
        if snap.state == SshConnectionState::Connected {
            let live = self.executor.check_state(&host).await?;
            if live == SshHostState::Disconnected {
                self.trigger_reconnect(host.clone());
                return Err(AppError::coded(
                    "SSH-024",
                    ErrorClass::Transient,
                    format!("{SSH_RECONNECTING_ERROR_MESSAGE} (host={})", host.alias),
                ));
            }
        }

        let forward = self
            .executor
            .forward_port(&host, local_port, remote_port)
            .await?;
        self.runtime.add_forward(&host.id, forward);
        let summary = self.build_summary(host, None, false).await;
        self.emit_summary(&summary);
        Ok(summary)
    }

    /// Cancels an active local port forward (`ssh -O cancel -L ...`) and removes it from host state.
    pub async fn cancel_port_forward(
        &self,
        profile_id: &str,
        local_port: u16,
        remote_port: u16,
    ) -> AppResult<SshHostSummary> {
        let host = self.store.get_ssh_profile(profile_id)?;
        let _cancelled = self
            .executor
            .cancel_forward(&host, local_port, remote_port)
            .await?;
        let _removed = self
            .runtime
            .remove_forward(&host.id, local_port, remote_port);
        let summary = self.build_summary(host, None, false).await;
        self.emit_summary(&summary);
        Ok(summary)
    }

    /// Executes a command over SSH and automatically offloads oversized stdout/stderr
    /// into SQLite `offloaded_refs` so large logs never bloat active LLM context.
    /// While a host is `Reconnecting`, returns an explicit `"连接中断，正在重连"` error (R12).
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
        let snap = self.runtime.snapshot(&host.id);
        if let SshConnectionState::Reconnecting { attempt, since } = snap.state {
            return Err(AppError::coded(
                "SSH-024",
                ErrorClass::Transient,
                format!(
                    "{SSH_RECONNECTING_ERROR_MESSAGE} (host={}, attempt={attempt}, since={since})",
                    host.alias
                ),
            ));
        }
        let waiting_for_user = match &snap.state {
            SshConnectionState::Stopped => Some("stopped by the user".to_string()),
            SshConnectionState::Failed { reason } => Some(format!("failed: {reason}")),
            _ => None,
        };
        if let Some(why) = waiting_for_user {
            return Err(AppError::coded(
                "SSH-034",
                ErrorClass::UserFixable,
                format!(
                    "SSH host '{}' is not connected ({why}). Click Connect to connect it again.",
                    host.alias
                ),
            ));
        }
        if snap.state == SshConnectionState::Connected {
            match self.executor.check_state(&host).await {
                Ok(SshHostState::Disconnected) => {
                    self.trigger_reconnect(host.clone());
                    return Err(AppError::coded(
                        "SSH-024",
                        ErrorClass::Transient,
                        format!("{SSH_RECONNECTING_ERROR_MESSAGE} (host={})", host.alias),
                    ));
                }
                Ok(_) | Err(_) => {}
            }
        }

        let raw = match self
            .executor
            .run_command(
                &host,
                &remote::in_remote_dir(&host, clean_cmd),
                self.command_timeout,
                cancel_rx,
            )
            .await
        {
            Ok(out) => out,
            Err(AppError::Cancelled(msg)) => {
                return Err(
                    if msg.contains("远端命令可能仍在运行")
                        || msg.contains(SSH_REMOTE_STOPPED_MARKER)
                        || msg.contains("may still be running")
                    {
                        AppError::Cancelled(msg)
                    } else {
                        AppError::Cancelled(format!(
                            "{SSH_CANCELLED_REMOTE_NOTICE} [host: {}]",
                            host.alias
                        ))
                    },
                );
            }
            Err(err) => {
                if snap.state == SshConnectionState::Connected {
                    if let Ok(SshHostState::Disconnected) = self.executor.check_state(&host).await {
                        self.trigger_reconnect(host.clone());
                        return Err(AppError::coded(
                            "SSH-024",
                            ErrorClass::Transient,
                            format!(
                                "{SSH_RECONNECTING_ERROR_MESSAGE} (host={}): {err}",
                                host.alias
                            ),
                        ));
                    }
                }
                return Err(err);
            }
        };

        let limit = if max_inline_chars > 0 {
            max_inline_chars
        } else {
            DEFAULT_STORED_OUTPUT_INLINE_CHARS
        };

        let stdout_chars = raw.stdout.chars().count();
        let stderr_chars = raw.stderr.chars().count();

        let (final_stdout, final_stderr, stored_output_id) =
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

                let (inline_stdout, _) = store_large_output(&ref_id, &raw.stdout, limit);
                let (inline_stderr, _) = store_large_output(&ref_id, &raw.stderr, limit);
                let preview = if !inline_stdout.is_empty() {
                    inline_stdout.chars().take(240).collect()
                } else {
                    inline_stderr.chars().take(240).collect()
                };

                let total_chars = full_payload.chars().count();
                let entry = StoredOutput {
                    ref_id: ref_id.clone(),
                    source: format!("ssh:{}: {}", host.alias, clean_cmd),
                    preview,
                    content: full_payload,
                    total_chars,
                    created_at: Utc::now().to_rfc3339(),
                };
                self.store
                    .save_stored_output_for_conversation(conversation_id, &entry)?;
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
            stored_output_id: stored_output_id,
            duration_ms: raw.duration_ms,
        })
    }
}

#[cfg(all(test, unix))]
#[path = "tests/ssh_manager_sshd.rs"]
mod sshd_tests;

#[cfg(test)]
#[path = "tests/ssh_manager_probe_reconnect.rs"]
mod tests;

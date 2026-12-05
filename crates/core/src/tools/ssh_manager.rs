//! 职责：OpenSSH 连接池管理（`SshManager`）、30s 探测缓存、自动重连与大输出转储。
//! 边界与依赖：位于 `crates/core/src/tools`（Layer 1），通过 `kernel::SshDriver` 与 `kernel::Store` 访问外部进程与数据库。
//! 核心不变量/约束：连接中断自动启动指数退避重连并恢复活跃端口转发；超大命令输出统一落盘 `stored_outputs`。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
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
pub(crate) const SSH_PROBE_CACHE_TTL: Duration = Duration::from_secs(30);
pub const SSH_CANCELLED_REMOTE_NOTICE: &str =
    "Stopped waiting for SSH command; the remote command may still be running (已停止等待，远端命令可能仍在运行)";
const SSH_REMOTE_STOPPED_MARKER: &str = "remote command was stopped";

pub fn ssh_cancel_left_remote_running(cancel_message: &str) -> bool {
    !cancel_message.contains(SSH_REMOTE_STOPPED_MARKER)
}

fn reconnecting_err(detail: String) -> AppError {
    AppError::coded("SSH-024", ErrorClass::Transient, detail)
}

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
    closing: Arc<AtomicBool>,
    shutdown_gate: Arc<tokio::sync::Mutex<()>>,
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
            closing: Arc::new(AtomicBool::new(false)),
            shutdown_gate: Arc::default(),
            status_sink: None,
            reconnect_base_backoff: SSH_RECONNECT_BASE_BACKOFF,
            reconnect_max_backoff: SSH_RECONNECT_MAX_BACKOFF,
            reconnect_max_duration: SSH_RECONNECT_MAX_DURATION,
        }
    }

    fn require_open(&self) -> AppResult<()> {
        if self.closing.load(Ordering::Acquire) {
            Err(AppError::Cancelled(
                "SSH connections are shutting down".into(),
            ))
        } else {
            Ok(())
        }
    }

    pub async fn shutdown(&self) -> AppResult<()> {
        let _shutdown = self.shutdown_gate.lock().await;
        self.closing.store(true, Ordering::Release);
        let mut draining = Vec::new();
        for id in self.runtime.profile_ids() {
            let gate = self.runtime.lock_profile(&id).await;
            let snapshot = self.runtime.snapshot(&id);
            self.runtime.mark_stopped(&id);
            let commands = self.runtime.commands(&id);
            commands.stop_and_drain().await;
            draining.push((id, gate, snapshot, commands));
        }
        let result = self.executor.shutdown();
        let mut unconfirmed = false;
        for (id, _gate, snapshot, commands) in draining {
            match &result {
                Ok(()) => unconfirmed |= commands.take_unconfirmed(),
                Err(error) => {
                    self.runtime.mark_failed(&id, error.to_string());
                    self.runtime.replace_forwards(&id, snapshot.forwards);
                }
            }
        }
        result?;
        if unconfirmed {
            return Err(AppError::coded(
                kernel::error::SSH_DISCONNECT_REMOTE_UNCONFIRMED,
                ErrorClass::Transient,
                SSH_CANCELLED_REMOTE_NOTICE,
            ));
        }
        Ok(())
    }

    pub fn with_status_sink(mut self, sink: Arc<dyn EventSink>) -> Self {
        self.status_sink = Some(sink);
        self
    }

    fn emit_summary(&self, summary: &SshHostSummary) {
        if let Some(sink) = &self.status_sink {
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
        let (reconnect_attempt, reconnect_since) = snap.state.reconnect_meta();
        SshHostSummary {
            id: cfg.id.clone(),
            alias: cfg.alias.clone(),
            label: cfg.label.clone(),
            read_only_mode: cfg.read_only_mode,
            state: override_state.unwrap_or_else(|| snap.state.to_host_state()),
            last_error: override_err.or(snap.last_error),
            updated_at: cfg.updated_at.clone(),
            remote_dir: cfg.remote_dir.clone(),
            forwards: snap.forwards,
            reconnect_attempt,
            reconnect_since,
        }
    }

    fn trigger_reconnect(&self, host: SshHostConfig) {
        if self.closing.load(Ordering::Acquire) {
            return;
        }
        let since = Utc::now().to_rfc3339();
        let Some(mut cancel_rx) = self.runtime.begin_reconnecting(&host.id, since.clone()) else {
            return;
        };
        tracing::warn!(module = "SSH", code = "SSH-024", profile_id = %host.id, alias = %host.alias, since = %since, "OpenSSH ControlMaster lost; starting exponential-backoff auto-reconnect");
        self.emit_summary(&self.summary_from_runtime(&host, None, None));

        let mgr = self.clone();
        tokio::spawn(async move {
            let (started, mut attempt) = (Instant::now(), 1_u32);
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
                let _lifecycle = mgr.runtime.lock_profile(&host.id).await;
                if *cancel_rx.borrow() || mgr.closing.load(Ordering::Acquire) {
                    return;
                }
                let host = match mgr.store.get_ssh_profile(&host.id) {
                    Ok(host) => host,
                    Err(AppError::NotFound(_)) => return,
                    Err(error) => {
                        tracing::warn!(
                            module = "SSH",
                            code = "SSH-027",
                            profile_id = %host.id,
                            error = %error,
                            "Cannot reload SSH profile before reconnect"
                        );
                        mgr.runtime.mark_failed(&host.id, error.to_string());
                        mgr.emit_summary(&mgr.summary_from_runtime(&host, None, None));
                        return;
                    }
                };
                match mgr.executor.connect(&host).await {
                    Ok(live_state) => {
                        let prior = mgr.runtime.mark_connected(&host.id);
                        let restored = mgr.restore_forwards(&host, prior).await;
                        mgr.runtime.replace_forwards(&host.id, restored);
                        tracing::info!(module = "SSH", code = "SSH-026", profile_id = %host.id, alias = %host.alias, attempt, "OpenSSH ControlMaster reconnected and restored active port forwards");
                        mgr.emit_summary(&mgr.summary_from_runtime(&host, Some(live_state), None));
                        return;
                    }
                    Err(err) => {
                        let elapsed = started.elapsed();
                        tracing::warn!(module = "SSH", code = "SSH-027", profile_id = %host.id, alias = %host.alias, attempt, elapsed_secs = elapsed.as_secs(), error = %err, "OpenSSH auto-reconnect attempt failed");
                        if elapsed >= mgr.reconnect_max_duration {
                            let reason = format!(
                                "SSH auto-reconnect stopped after {attempt} consecutive failures over {}s (last error: {err}). Click Connect to retry manually.",
                                elapsed.as_secs()
                            );
                            mgr.runtime.mark_failed(&host.id, reason);
                            mgr.emit_summary(&mgr.summary_from_runtime(&host, None, None));
                            return;
                        }
                        let msg =
                            format!("{SSH_RECONNECTING_ERROR_MESSAGE} (attempt {attempt}: {err})");
                        attempt = attempt.saturating_add(1);
                        mgr.runtime.update_reconnect_attempt(&host.id, attempt, msg);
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
                    tracing::warn!(module = "SSH", code = "SSH-025", alias = %host.alias, local_port = fwd.local_port, remote_port = fwd.remote_port, error = %err, "Failed to restore SSH port forward after reconnect")
                }
            }
        }
        restored
    }

    fn probe_records(&self) -> MutexGuard<'_, HashMap<String, SshProbeRecord>> {
        self.probe_cache.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn fresh_probe(
        &self,
        cfg: &SshHostConfig,
        runtime: &SshConnectionState,
    ) -> Option<SshHostState> {
        self.probe_records().get(&cfg.id).and_then(|r| {
            (r.captured_at.elapsed() < SSH_PROBE_CACHE_TTL
                && r.alias == cfg.alias
                && &r.runtime == runtime)
                .then_some(r.state)
        })
    }

    pub fn list_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>> {
        self.executor.list_config_aliases()
    }

    pub async fn host_key_target(
        &self,
        alias: &str,
    ) -> AppResult<(String, u16, std::path::PathBuf)> {
        self.executor.host_key_target(alias).await
    }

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
        let probed = self.executor.check_state(&cfg).await.unwrap_or_else(|err| {
            tracing::warn!(code = "SSH-011", alias = %cfg.alias, error = %err, "Failed to query live SSH host state");
            SshHostState::Disconnected
        });
        if snap.state == SshConnectionState::Connected && probed == SshHostState::Disconnected {
            self.trigger_reconnect(cfg.clone());
            return self.summary_from_runtime(&cfg, None, last_error);
        }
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

    pub async fn probe_profiles_cached(&self) -> AppResult<Vec<SshHostSummary>> {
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
        Ok(self
            .build_summary(self.store.get_ssh_profile(profile_id)?, None, false)
            .await)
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
        let _lifecycle = self.runtime.lock_profile(&profile.id).await;
        let mut profile = profile.clone();
        profile.remote_dir = self
            .store
            .list_ssh_profiles()?
            .into_iter()
            .find(|h| h.id == profile.id)
            .and_then(|h| h.remote_dir);
        Ok(self
            .build_summary(self.store.save_ssh_profile(&profile)?, None, false)
            .await)
    }

    pub async fn delete_profile(&self, profile_id: &str) -> AppResult<bool> {
        let _lifecycle = self.runtime.lock_profile(profile_id).await;
        let cfg = match self.store.get_ssh_profile(profile_id) {
            Ok(cfg) => cfg,
            Err(AppError::NotFound(_)) => return Ok(false),
            Err(error) => return Err(error),
        };
        self.disconnect_host(&cfg).await?;
        self.runtime.remove_host(profile_id);
        self.store.delete_ssh_profile(profile_id)
    }

    pub async fn connect_profile(
        &self,
        profile_id: &str,
        read_only_mode: bool,
    ) -> AppResult<SshHostSummary> {
        let _lifecycle = self.runtime.lock_profile(profile_id).await;
        self.require_open()?;
        let mut cfg = self.store.get_ssh_profile(profile_id)?;
        if cfg.read_only_mode != read_only_mode {
            cfg.read_only_mode = read_only_mode;
            cfg = self.store.save_ssh_profile(&cfg)?;
        }
        self.runtime.mark_connecting(&cfg.id);
        self.emit_summary(&self.summary_from_runtime(&cfg, None, None));

        match self.executor.connect(&cfg).await {
            Ok(state) => {
                let prior = self.runtime.mark_connected(&cfg.id);
                if !prior.is_empty() {
                    let restored = self.restore_forwards(&cfg, prior).await;
                    self.runtime.replace_forwards(&cfg.id, restored);
                }
                let summary = self.summary_from_runtime(&cfg, Some(state), None);
                self.emit_summary(&summary);
                Ok(summary)
            }
            Err(err) => {
                self.runtime.mark_failed(&cfg.id, err.to_string());
                self.emit_summary(&self.summary_from_runtime(&cfg, None, Some(err.to_string())));
                Err(err)
            }
        }
    }

    /// Replace the initial transport failure with the outcome of its host-key approval.
    /// A newer connection state must not be overwritten by an older approval response.
    pub async fn finish_connect_failure(
        &self,
        profile_id: &str,
        expected_error: &str,
        error: &AppError,
    ) -> AppResult<SshHostSummary> {
        let _lifecycle = self.runtime.lock_profile(profile_id).await;
        let cfg = self.store.get_ssh_profile(profile_id)?;
        let snapshot = self.runtime.snapshot(profile_id);
        if matches!(snapshot.state, SshConnectionState::Failed { .. })
            && snapshot.last_error.as_deref() == Some(expected_error)
        {
            self.runtime.mark_failed(profile_id, error.to_string());
        }
        let summary = self.summary_from_runtime(&cfg, None, None);
        self.emit_summary(&summary);
        Ok(summary)
    }

    pub async fn disconnect_profile(&self, profile_id: &str) -> AppResult<SshHostSummary> {
        let _lifecycle = self.runtime.lock_profile(profile_id).await;
        self.disconnect_host(&self.store.get_ssh_profile(profile_id)?)
            .await
    }

    async fn disconnect_host(&self, cfg: &SshHostConfig) -> AppResult<SshHostSummary> {
        let forwards = self.runtime.snapshot(&cfg.id).forwards;
        self.runtime.mark_stopped(&cfg.id);
        let commands = self.runtime.commands(&cfg.id);
        commands.stop_and_drain().await;
        let mut result = self.executor.disconnect(cfg).await;
        let local_closed = result
            .as_ref()
            .err()
            .is_none_or(|error| error.code() == kernel::error::SSH_DISCONNECT_REMOTE_UNCONFIRMED);
        let unconfirmed = local_closed && commands.take_unconfirmed();
        if result.is_ok() && unconfirmed {
            result = Err(AppError::coded(
                kernel::error::SSH_DISCONNECT_REMOTE_UNCONFIRMED,
                ErrorClass::Transient,
                format!("{SSH_CANCELLED_REMOTE_NOTICE} [host: {}]", cfg.alias),
            ));
        }
        if let Err(error) = &result {
            // SSH-033 means the local master is gone but remote work could not be confirmed.
            if error.code() != kernel::error::SSH_DISCONNECT_REMOTE_UNCONFIRMED {
                self.runtime.mark_failed(&cfg.id, error.to_string());
                self.runtime.replace_forwards(&cfg.id, forwards);
            }
        }
        self.probe_records().remove(&cfg.id);
        let summary =
            self.summary_from_runtime(cfg, None, result.as_ref().err().map(ToString::to_string));
        self.emit_summary(&summary);
        result.map(|()| summary)
    }

    pub async fn add_port_forward(
        &self,
        profile_id: &str,
        local_port: u16,
        remote_port: u16,
    ) -> AppResult<SshHostSummary> {
        let _lifecycle = self.runtime.lock_profile(profile_id).await;
        self.require_open()?;
        let host = self.store.get_ssh_profile(profile_id)?;
        let snap = self.runtime.snapshot(&host.id);
        if snap.state.is_reconnecting() {
            return Err(reconnecting_err(format!(
                "{SSH_RECONNECTING_ERROR_MESSAGE} (host={})",
                host.alias
            )));
        }
        if snap.state == SshConnectionState::Connected
            && self.executor.check_state(&host).await? == SshHostState::Disconnected
        {
            self.trigger_reconnect(host.clone());
            return Err(reconnecting_err(format!(
                "{SSH_RECONNECTING_ERROR_MESSAGE} (host={})",
                host.alias
            )));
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

    pub async fn cancel_port_forward(
        &self,
        profile_id: &str,
        local_port: u16,
        remote_port: u16,
    ) -> AppResult<SshHostSummary> {
        let _lifecycle = self.runtime.lock_profile(profile_id).await;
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
            return Err(AppError::InvalidInput("SSH command cannot be empty".into()));
        }
        let lifecycle = self.runtime.lock_profile(profile_id).await;
        self.require_open()?;
        let host = self.store.get_ssh_profile(profile_id)?;
        let snap = self.runtime.snapshot(&host.id);
        if let SshConnectionState::Reconnecting { attempt, since } = snap.state {
            return Err(reconnecting_err(format!(
                "{SSH_RECONNECTING_ERROR_MESSAGE} (host={}, attempt={attempt}, since={since})",
                host.alias
            )));
        }
        let why = match &snap.state {
            SshConnectionState::Stopped => Some("stopped by the user".into()),
            SshConnectionState::Failed { reason } => Some(format!("failed: {reason}")),
            _ => None,
        };
        if let Some(why) = why {
            return Err(AppError::coded(
                "SSH-034",
                ErrorClass::UserFixable,
                format!(
                    "SSH host '{}' is not connected ({why}). Click Connect to connect it again.",
                    host.alias
                ),
            ));
        }
        if snap.state == SshConnectionState::Connected
            && matches!(
                self.executor.check_state(&host).await,
                Ok(SshHostState::Disconnected)
            )
        {
            self.trigger_reconnect(host.clone());
            return Err(reconnecting_err(format!(
                "{SSH_RECONNECTING_ERROR_MESSAGE} (host={})",
                host.alias
            )));
        }

        let mut command_lease = self.runtime.commands(&host.id).admit().await;
        let cancel_rx = command_lease.cancellation(cancel_rx);
        drop(lifecycle);
        let outcome = self
            .executor
            .run_command(
                &host,
                &remote::in_remote_dir(&host, clean_cmd),
                self.command_timeout,
                Some(cancel_rx),
            )
            .await;
        command_lease.finish(&outcome);
        drop(command_lease);
        let raw = match outcome {
            Ok(out) => out,
            Err(AppError::Cancelled(msg)) => {
                let already_tagged = msg.contains("远端命令可能仍在运行")
                    || msg.contains(SSH_REMOTE_STOPPED_MARKER)
                    || msg.contains("may still be running");
                return Err(AppError::Cancelled(if already_tagged {
                    msg
                } else {
                    format!("{SSH_CANCELLED_REMOTE_NOTICE} [host: {}]", host.alias)
                }));
            }
            Err(err) => {
                if self.runtime.snapshot(&host.id).state == SshConnectionState::Connected
                    && matches!(
                        self.executor.check_state(&host).await,
                        Ok(SshHostState::Disconnected)
                    )
                {
                    self.trigger_reconnect(host.clone());
                    return Err(reconnecting_err(format!(
                        "{SSH_RECONNECTING_ERROR_MESSAGE} (host={}): {err}",
                        host.alias
                    )));
                }
                return Err(err);
            }
        };

        let limit = if max_inline_chars > 0 {
            max_inline_chars
        } else {
            DEFAULT_STORED_OUTPUT_INLINE_CHARS
        };
        let (final_stdout, final_stderr, stored_output_id) =
            if raw.stdout.chars().count() > limit || raw.stderr.chars().count() > limit {
                let ref_id = format!("ref_ssh_{}", &Uuid::new_v4().to_string()[..8]);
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
                let src = if !inline_stdout.is_empty() {
                    &inline_stdout
                } else {
                    &inline_stderr
                };
                let entry = StoredOutput {
                    ref_id: ref_id.clone(),
                    source: format!("ssh:{}: {clean_cmd}", host.alias),
                    preview: src.chars().take(240).collect(),
                    total_chars: full_payload.chars().count(),
                    content: full_payload,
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
            command: clean_cmd.into(),
            exit_code: raw.exit_code,
            stdout: final_stdout,
            stderr: final_stderr,
            stored_output_id,
            duration_ms: raw.duration_ms,
        })
    }
}

#[cfg(test)]
mod test_hooks {
    use super::*;

    impl SshManager {
        pub(super) fn with_reconnect_timing(
            mut self,
            base: Duration,
            max_b: Duration,
            max_d: Duration,
        ) -> Self {
            (
                self.reconnect_base_backoff,
                self.reconnect_max_backoff,
                self.reconnect_max_duration,
            ) = (base, max_b, max_d);
            self
        }
    }
}

#[cfg(all(test, unix))]
#[path = "tests/ssh_manager_sshd.rs"]
mod sshd_tests;

#[cfg(test)]
#[path = "tests/ssh_manager_probe_reconnect.rs"]
mod tests;

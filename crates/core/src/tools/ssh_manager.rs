use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use tokio::sync::watch;
use uuid::Uuid;

use crate::context::store_large_output;
use kernel::{
    AppError, AppResult, StoredOutput, SshConfigAlias, SshDriver, SshExecResult, SshHostConfig,
    SshHostState, SshHostSummary, Store, DEFAULT_STORED_OUTPUT_INLINE_CHARS,
};

pub const DEFAULT_SSH_TIMEOUT_SECS: u64 = 30;
/// M13 #5: SSH host probe cache TTL on the Send hot path.
/// Invalidated immediately on `save_profile`, `delete_profile`, `connect_profile`,
/// and `disconnect_profile`, and expires automatically after 30 seconds.
pub(crate) const SSH_PROBE_CACHE_TTL: Duration = Duration::from_secs(30);
pub const SSH_CANCELLED_REMOTE_NOTICE: &str =
    "Stopped waiting for SSH command; the remote command may still be running (已停止等待，远端命令可能仍在运行)";

#[derive(Debug, Clone)]
struct SshProbeCacheEntry {
    captured_at: Instant,
    profiles: Vec<SshHostSummary>,
}

#[derive(Clone)]
pub struct SshManager {
    store: Arc<dyn Store>,
    executor: Arc<dyn SshDriver>,
    command_timeout: Duration,
    probe_cache: Arc<Mutex<Option<SshProbeCacheEntry>>>,
}

impl SshManager {
    pub fn new(store: Arc<dyn Store>, executor: Arc<dyn SshDriver>) -> Self {
        Self {
            store,
            executor,
            command_timeout: Duration::from_secs(DEFAULT_SSH_TIMEOUT_SECS),
            probe_cache: Arc::new(Mutex::new(None)),
        }
    }

    fn invalidate_probe_cache(&self) {
        let mut guard = self
            .probe_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = None;
    }

    fn read_fresh_probe_cache(&self) -> Option<Vec<SshHostSummary>> {
        let guard = self
            .probe_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match guard.as_ref() {
            Some(entry) if entry.captured_at.elapsed() < SSH_PROBE_CACHE_TTL => {
                Some(entry.profiles.clone())
            }
            Some(_) | None => None,
        }
    }

    fn write_probe_cache(&self, profiles: Vec<SshHostSummary>) {
        let mut guard = self
            .probe_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(SshProbeCacheEntry {
            captured_at: Instant::now(),
            profiles,
        });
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
        if hosts.is_empty() {
            self.write_probe_cache(Vec::new());
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity(hosts.len());
        for cfg in hosts {
            out.push(self.build_summary(cfg, None).await);
        }
        self.write_probe_cache(out.clone());
        Ok(out)
    }

    /// M13 #5: Hot-path SSH probe using the 30s TTL cache.
    /// Completely skips SSH probing when 0 hosts are configured, and refreshes on cache miss
    /// or after explicit invalidation (`save_profile`, `delete_profile`, `connect_profile`,
    /// `disconnect_profile`).
    pub(crate) async fn probe_profiles_cached(&self) -> AppResult<Vec<SshHostSummary>> {
        if let Some(cached) = self.read_fresh_probe_cache() {
            return Ok(cached);
        }
        let hosts = self.store.list_ssh_profiles()?;
        if hosts.is_empty() {
            self.write_probe_cache(Vec::new());
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity(hosts.len());
        for cfg in hosts {
            out.push(self.build_summary(cfg, None).await);
        }
        self.write_probe_cache(out.clone());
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
        self.invalidate_probe_cache();
        Ok(self.build_summary(saved, None).await)
    }

    pub fn delete_profile(&self, profile_id: &str) -> AppResult<bool> {
        let deleted = self.store.delete_ssh_profile(profile_id)?;
        self.invalidate_probe_cache();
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
        let state = self.executor.connect(&cfg).await?;
        self.invalidate_probe_cache();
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
        self.invalidate_probe_cache();
        Ok(self.build_summary(cfg, None).await)
    }

    /// Executes a command over SSH and automatically offloads oversized stdout/stderr
    /// into SQLite `offloaded_refs` so large logs never bloat active LLM context.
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use async_trait::async_trait;
    use kernel::SshRawOutput;
    use store::SqliteStore;

    struct CountingSshDriver {
        check_calls: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl SshDriver for CountingSshDriver {
        fn list_config_aliases(&self) -> AppResult<Vec<SshConfigAlias>> {
            Ok(Vec::new())
        }
        async fn check_state(&self, _host: &SshHostConfig) -> AppResult<SshHostState> {
            self.check_calls.fetch_add(1, Ordering::SeqCst);
            Ok(SshHostState::DirectAvailable)
        }
        async fn connect(&self, _host: &SshHostConfig) -> AppResult<SshHostState> {
            Ok(SshHostState::Connected)
        }
        async fn disconnect(&self, _host: &SshHostConfig) -> AppResult<()> {
            Ok(())
        }
        async fn run_command(
            &self,
            _host: &SshHostConfig,
            _command: &str,
            _timeout: Duration,
            _cancel: Option<watch::Receiver<bool>>,
        ) -> AppResult<SshRawOutput> {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn ssh_probe_cache_skips_when_empty_caches_within_ttl_and_invalidates_on_save_delete() {
        let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().expect("store"));
        let calls = Arc::new(AtomicUsize::new(0));
        let driver: Arc<dyn SshDriver> = Arc::new(CountingSshDriver {
            check_calls: Arc::clone(&calls),
        });
        let mgr = SshManager::new(Arc::clone(&store), driver);

        // 0 configured hosts -> completely skips SSH probing.
        let empty = mgr.probe_profiles_cached().await.expect("empty probe");
        assert!(empty.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        // Saving a host invalidates the cache.
        let host = SshHostConfig {
            id: "host-1".to_string(),
            alias: "staging-box".to_string(),
            label: "Staging".to_string(),
            read_only_mode: true,
            updated_at: String::new(),
        };
        let _saved = mgr.save_profile(&host).await.expect("save host");
        let after_save_calls = calls.load(Ordering::SeqCst);
        assert_eq!(after_save_calls, 1, "save_profile probes once for returned summary");

        // First cached probe misses (invalidated by save), second hits 30s TTL cache.
        let first = mgr.probe_profiles_cached().await.expect("first cached probe");
        assert_eq!(first.len(), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 2);

        let second = mgr.probe_profiles_cached().await.expect("second cached probe");
        assert_eq!(second.len(), 1);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "second probe within 30s TTL must hit cache without re-probing"
        );

        // Deleting host invalidates cache immediately; next probe sees 0 hosts with 0 probes.
        let deleted = mgr.delete_profile("host-1").expect("delete host");
        assert!(deleted);
        let after_delete = mgr.probe_profiles_cached().await.expect("probe after delete");
        assert!(after_delete.is_empty());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
}

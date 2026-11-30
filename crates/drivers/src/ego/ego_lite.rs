use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::{watch, Mutex, RwLock};
use uuid::Uuid;

use crate::ego::script::build_finish_script;
pub use crate::ego::script::{
    build_compound_script, clean_and_truncate_snapshot, summarize_snapshot,
    DEFAULT_MAX_SNAPSHOT_CHARS,
};
use crate::ego::BrowserDriver;
use kernel::{
    AppError, AppResult, BrowserControlState, BrowserSpaceState, BrowserSpaceStatus,
};

pub const DEFAULT_SCRIPT_TIMEOUT_MS: u64 = 30_000;

#[derive(Debug, Clone)]
pub struct EgoLiteConfig {
    pub binary_path: Option<PathBuf>,
    pub server_name: Option<String>,
    pub stale_ttl: Duration,
    pub max_spaces: usize,
    pub timeout_ms: u64,
    pub default_max_snapshot_chars: usize,
    pub capture_screenshot: bool,
}

impl Default for EgoLiteConfig {
    fn default() -> Self {
        Self {
            binary_path: None,
            server_name: None,
            stale_ttl: Duration::from_secs(30 * 60),
            max_spaces: 8,
            timeout_ms: DEFAULT_SCRIPT_TIMEOUT_MS,
            default_max_snapshot_chars: DEFAULT_MAX_SNAPSHOT_CHARS,
            capture_screenshot: true,
        }
    }
}

pub(super) struct ManagedSpace {
    pub(super) state: BrowserSpaceState,
    pub(super) ego_task_space_id: Option<i64>,
    pub(super) ego_space_name: String,
    pub(super) profile_id: Option<String>,
    pub(super) control_state: BrowserControlState,
    pub(super) created_by_noexp: bool,
    pub(super) page_label: String,
    pub(super) last_activity: Instant,
    pub(super) exec_lock: Arc<Mutex<()>>,
    pub(super) active_cancel_tx: Option<watch::Sender<bool>>,
}

/// Ensures any noexp-created ego lite TaskSpaces still alive when the app exits are closed
/// via `finish({ keep: [] })` (Section 6.7).
pub(super) struct EgoCleanupGuard {
    config: EgoLiteConfig,
    created_ego_ids: StdMutex<HashSet<i64>>,
}

impl EgoCleanupGuard {
    pub(super) fn track(&self, ego_id: i64) {
        let mut guard = self
            .created_ego_ids
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.insert(ego_id);
    }

    pub(super) fn untrack(&self, ego_id: i64) {
        let mut guard = self
            .created_ego_ids
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.remove(&ego_id);
    }
}

impl Drop for EgoCleanupGuard {
    fn drop(&mut self) {
        let ego_ids: Vec<i64> = {
            let mut guard = self
                .created_ego_ids
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.drain().collect()
        };
        if ego_ids.is_empty() {
            return;
        }
        let Ok(bin) = resolve_binary_for_config(&self.config) else {
            return;
        };
        for ego_id in ego_ids {
            let script = build_finish_script(ego_id);
            let mut cmd = std::process::Command::new(&bin);
            if let Some(ref server_name) = self.config.server_name {
                if !server_name.trim().is_empty() {
                    cmd.arg(format!("--ego-server-name={}", server_name.trim()));
                }
            }
            let spawned = cmd
                .arg("nodejs")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            if let Ok(mut child) = spawned {
                if let Some(mut stdin) = child.stdin.take() {
                    use std::io::Write;
                    if let Err(err) = stdin.write_all(script.as_bytes()) {
                        tracing::debug!(
                            module = "BRW",
                            code = "BRW-010",
                            ego_id,
                            error = %err,
                            "Best-effort finish stdin write failed during exit cleanup"
                        );
                    }
                }
                if let Err(err) = child.wait() {
                    tracing::debug!(
                        module = "BRW",
                        code = "BRW-010",
                        ego_id,
                        error = %err,
                        "Best-effort finish wait failed during exit cleanup"
                    );
                }
            }
        }
    }
}

fn resolve_binary_for_config(config: &EgoLiteConfig) -> Result<PathBuf, AppError> {
    if let Some(explicit) = &config.binary_path {
        if explicit.is_file() {
            return Ok(explicit.clone());
        }
        return Err(AppError::Browser(format!(
            "Configured ego-browser binary does not exist: {}",
            explicit.display()
        )));
    }

    if let Some(env_bin) = std::env::var_os("EGO_BROWSER_BIN") {
        let candidate = PathBuf::from(env_bin);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    if let Some(home) = std::env::var_os("HOME") {
        let local_bin = PathBuf::from(home).join(".local/bin/ego-browser");
        if local_bin.is_file() {
            return Ok(local_bin);
        }
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("ego-browser");
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    for fallback in [
        "/opt/homebrew/bin/ego-browser",
        "/usr/local/bin/ego-browser",
    ] {
        let candidate = PathBuf::from(fallback);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    Err(AppError::Browser(
        "ego-browser binary not found (checked EGO_BROWSER_BIN, ~/.local/bin/ego-browser, PATH, /opt/homebrew/bin, and /usr/local/bin)"
            .to_string(),
    ))
}

/// Production driver backed by the locally installed `ego-browser` binary (Section 6.7).
/// Implements the complete TaskSpace ownership state machine (`Idle` / `Agent` / `HandedOff` / `User`),
/// `handOff()` / `takeOverTaskSpace()`, `profiles()`, startup version probe, cancellation, and cleanup.
#[derive(Clone)]
pub struct EgoLiteDriver {
    pub(super) config: EgoLiteConfig,
    pub(super) spaces: Arc<RwLock<HashMap<String, ManagedSpace>>>,
    cached_version: Arc<RwLock<Option<String>>>,
    pub(super) cleanup: Arc<EgoCleanupGuard>,
}

impl Default for EgoLiteDriver {
    fn default() -> Self {
        Self::new(EgoLiteConfig::default())
    }
}

impl EgoLiteDriver {
    pub fn new(config: EgoLiteConfig) -> Self {
        let cleanup = Arc::new(EgoCleanupGuard {
            config: config.clone(),
            created_ego_ids: StdMutex::new(HashSet::new()),
        });
        Self {
            config,
            spaces: Arc::new(RwLock::new(HashMap::new())),
            cached_version: Arc::new(RwLock::new(None)),
            cleanup,
        }
    }

    pub fn config(&self) -> &EgoLiteConfig {
        &self.config
    }

    pub fn resolve_binary_path(&self) -> Result<PathBuf, AppError> {
        resolve_binary_for_config(&self.config)
    }

    /// Returns `true` if the `ego-browser` binary is currently available on this host.
    pub fn is_installed(&self) -> bool {
        self.resolve_binary_path().is_ok()
    }

    /// Returns the cached `ego-browser --version` string if probed.
    pub async fn cached_version(&self) -> Option<String> {
        self.cached_version.read().await.clone()
    }

    /// Returns the tracked TaskSpace ownership state for `space_id`.
    pub async fn space_control_state(&self, space_id: &str) -> Option<BrowserControlState> {
        self.spaces
            .read()
            .await
            .get(space_id)
            .map(|s| s.control_state)
    }

    /// Allocates a new Space bound to an optional isolated ego lite `profile_id` (Section 6.7).
    pub async fn allocate_space_with_profile(
        &self,
        conversation_id: Option<String>,
        profile_id: Option<String>,
    ) -> Result<BrowserSpaceState, AppError> {
        self.reclaim_stale_spaces().await;

        let mut evicted_ego_id = None;
        let state = {
            let mut guard = self.spaces.write().await;

            if guard.len() >= self.config.max_spaces.max(1) {
                let oldest_idle = guard
                    .iter()
                    .filter(|(_, s)| {
                        matches!(
                            s.state.status,
                            BrowserSpaceStatus::Idle | BrowserSpaceStatus::Closed
                        )
                    })
                    .min_by_key(|(_, s)| s.last_activity)
                    .map(|(id, _)| id.clone());

                if let Some(evict_id) = oldest_idle {
                    if let Some(removed) = guard.remove(&evict_id) {
                        if removed.created_by_noexp {
                            evicted_ego_id = removed.ego_task_space_id;
                        }
                    }
                } else {
                    return Err(AppError::Browser(format!(
                        "Maximum concurrent browser spaces ({}) reached and all spaces are active",
                        self.config.max_spaces
                    )));
                }
            }

            let raw_id = Uuid::new_v4().simple().to_string();
            let short_id = raw_id.get(..8).unwrap_or(&raw_id);
            let space_id = format!("space-{short_id}");
            let now_rfc3339 = Utc::now().to_rfc3339();
            let state = BrowserSpaceState {
                space_id: space_id.clone(),
                conversation_id,
                url: "about:blank".to_string(),
                title: "New Space".to_string(),
                status: BrowserSpaceStatus::Idle,
                last_snapshot_summary: None,
                screenshot_base64: None,
                updated_at: now_rfc3339,
            };

            guard.insert(
                space_id.clone(),
                ManagedSpace {
                    state: state.clone(),
                    ego_task_space_id: None,
                    ego_space_name: format!("noexp-{space_id}"),
                    profile_id: profile_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
                    control_state: BrowserControlState::Idle,
                    created_by_noexp: true,
                    page_label: "p1".to_string(),
                    last_activity: Instant::now(),
                    exec_lock: Arc::new(Mutex::new(())),
                    active_cancel_tx: None,
                },
            );

            state
        };

        if let Some(ego_id) = evicted_ego_id {
            self.cleanup.untrack(ego_id);
            if let Err(err) = self.finish_ego_space_best_effort(ego_id).await {
                tracing::warn!(
                    code = "BRW-010",
                    ego_id,
                    error = %err,
                    "Best-effort cleanup of evicted ego space failed"
                );
            }
        }

        Ok(state)
    }

    /// Closes and cleans up all noexp-created spaces associated with a deleted conversation (Section 6.7).
    pub async fn release_spaces_for_conversation(&self, conversation_id: &str) -> usize {
        let space_ids: Vec<String> = {
            let guard = self.spaces.read().await;
            guard
                .iter()
                .filter(|(_, s)| s.state.conversation_id.as_deref() == Some(conversation_id))
                .map(|(id, _)| id.clone())
                .collect()
        };
        let mut released = 0;
        for id in space_ids {
            match self.release_space(&id).await {
                Ok(true) => released += 1,
                Ok(false) => {}
                Err(err) => {
                    tracing::warn!(
                        module = "BRW",
                        code = "BRW-010",
                        space_id = %id,
                        error = %err,
                        "Failed to release browser space during conversation deletion"
                    );
                }
            }
        }
        released
    }

    /// Reclaims stale `Idle` / `Closed` spaces exceeding `stale_ttl`.
    /// Never evicts `Busy` or `AwaitingApproval` spaces.
    pub async fn reclaim_stale_spaces(&self) -> usize {
        let now = Instant::now();
        let mut stale_ids = Vec::new();
        let mut ego_ids_to_close = Vec::new();

        {
            let mut guard = self.spaces.write().await;
            for (id, space) in guard.iter() {
                let reclaimable = matches!(
                    space.state.status,
                    BrowserSpaceStatus::Idle | BrowserSpaceStatus::Closed
                );
                if reclaimable && now.duration_since(space.last_activity) >= self.config.stale_ttl {
                    stale_ids.push(id.clone());
                    if space.created_by_noexp {
                        if let Some(ego_id) = space.ego_task_space_id {
                            ego_ids_to_close.push(ego_id);
                        }
                    }
                }
            }
            for id in &stale_ids {
                guard.remove(id);
            }
        }

        for ego_id in ego_ids_to_close {
            self.cleanup.untrack(ego_id);
            if let Err(err) = self.finish_ego_space_best_effort(ego_id).await {
                tracing::warn!(
                    code = "BRW-010",
                    ego_id,
                    error = %err,
                    "Best-effort cleanup of stale ego space failed"
                );
            }
        }

        stale_ids.len()
    }

    /// Probes the local `ego-browser --version` binary, caches it, and logs version info (Section 6.7).
    pub async fn health_check(&self) -> AppResult<String> {
        let bin = self.resolve_binary_path()?;
        let mut cmd = Command::new(&bin);
        cmd.arg("--version")
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let probe_timeout = Duration::from_millis(self.config.timeout_ms.clamp(500, 10_000));
        let output = tokio::time::timeout(probe_timeout, cmd.output())
            .await
            .map_err(|_| {
                AppError::Browser(format!(
                    "ego-browser health check timed out after {}ms",
                    probe_timeout.as_millis()
                ))
            })?
            .map_err(|err| {
                AppError::Browser(format!(
                    "Failed to run ego-browser --version ({}): {err}",
                    bin.display()
                ))
            })?;

        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

        if !output.status.success() {
            let detail = if !stderr.trim().is_empty() {
                stderr.trim().to_string()
            } else {
                format!("exit status {}", output.status)
            };
            return Err(AppError::Browser(format!(
                "ego-browser health check failed: {detail}"
            )));
        }

        let summary = stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" | ");
        let version = if summary.is_empty() {
            "ego-browser ready".to_string()
        } else {
            summary
        };

        {
            let mut cached = self.cached_version.write().await;
            if cached.as_deref() != Some(version.as_str()) {
                tracing::info!(
                    module = "BRW",
                    code = "BRW-001",
                    version = %version,
                    binary = %bin.display(),
                    "Detected local ego-browser runtime version"
                );
                *cached = Some(version.clone());
            }
        }
        Ok(version)
    }

    pub(super) async fn finish_ego_space_best_effort(&self, ego_space_id: i64) -> Result<(), AppError> {
        let script = build_finish_script(ego_space_id);
        self.run_node_script(&script, None).await.map(|_| ())
    }

    pub(super) async fn run_node_script(
        &self,
        script: &str,
        mut cancel_rx: Option<watch::Receiver<bool>>,
    ) -> Result<String, AppError> {
        let bin = self.resolve_binary_path()?;
        let mut cmd = Command::new(&bin);
        if let Some(server_name) = &self.config.server_name {
            if !server_name.trim().is_empty() {
                cmd.arg(format!("--ego-server-name={}", server_name.trim()));
            }
        }
        cmd.arg("nodejs")
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|err| {
            AppError::Browser(format!(
                "Failed to spawn ego-browser ({}): {err}",
                bin.display()
            ))
        })?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(script.as_bytes()).await.map_err(|err| {
                AppError::Browser(format!("Failed writing script to ego-browser stdin: {err}"))
            })?;
            stdin.shutdown().await.map_err(|err| {
                AppError::Browser(format!("Failed closing ego-browser stdin: {err}"))
            })?;
        }

        let timeout_ms = self.config.timeout_ms.max(100);
        let wait_fut = child.wait_with_output();

        let output = if let Some(ref mut rx) = cancel_rx {
            tokio::select! {
                biased;
                _ = async {
                    while !*rx.borrow() {
                        if rx.changed().await.is_err() {
                            std::future::pending::<()>().await;
                        }
                    }
                } => {
                    // Dropping `wait_fut` triggers `kill_on_drop(true)` immediately.
                    return Err(AppError::Cancelled(
                        "Browser action cancelled by user".to_string(),
                    ));
                }
                res = tokio::time::timeout(Duration::from_millis(timeout_ms), wait_fut) => {
                    res.map_err(|_| {
                        AppError::Browser(format!(
                            "ego-browser command timed out after {timeout_ms}ms"
                        ))
                    })?
                    .map_err(|err| {
                        AppError::Browser(format!("Failed waiting for ego-browser process: {err}"))
                    })?
                }
            }
        } else {
            tokio::time::timeout(Duration::from_millis(timeout_ms), wait_fut)
                .await
                .map_err(|_| {
                    AppError::Browser(format!(
                        "ego-browser command timed out after {timeout_ms}ms"
                    ))
                })?
                .map_err(|err| {
                    AppError::Browser(format!("Failed waiting for ego-browser process: {err}"))
                })?
        };

        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();

        if !output.status.success() {
            let detail = if !stderr.trim().is_empty() {
                stderr.trim().to_string()
            } else if !stdout.trim().is_empty() {
                stdout.trim().to_string()
            } else {
                format!("exit status {}", output.status)
            };
            return Err(AppError::Browser(format!(
                "ego-browser execution failed (daemon unavailable or script error): {detail}"
            )));
        }

        Ok(stdout)
    }
}


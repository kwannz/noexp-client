use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use chrono::Utc;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::{watch, Mutex, OwnedSemaphorePermit, RwLock, Semaphore};
use uuid::Uuid;

use crate::ego::script::build_finish_script;
pub use crate::ego::script::{
    build_compound_script, clean_and_truncate_snapshot, summarize_snapshot,
    DEFAULT_MAX_SNAPSHOT_CHARS,
};
#[cfg(test)]
use crate::ego::BrowserDriver;
use kernel::{
    AppError, AppResult, BrowserControlState, BrowserSpaceState, BrowserSpaceStatus, ErrorClass,
};

pub const DEFAULT_SCRIPT_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_MAX_PAGES_PER_SPACE: usize = 8;

/// Derives an inner ego-browser step timeout strictly smaller than the outer process timeout
/// so in-page operations finish or report structured timeout errors before the process is killed (M14).
pub(super) fn compute_step_timeout_ms(process_timeout_ms: u64) -> u64 {
    let proc_ms = process_timeout_ms.max(100);
    if proc_ms > 5_000 {
        proc_ms - 5_000
    } else {
        ((proc_ms * 3) / 4).max(50).min(proc_ms - 1)
    }
}

/// Output captured from a single `ego-browser nodejs` process invocation, including any
/// `[ego-browser:notice]` lines surfaced on stdout or stderr (M14).
pub(super) struct ScriptRunOutput {
    pub(super) result_stream: String,
    pub(super) notices: Vec<String>,
}

pub(super) fn extract_ego_notices(stdout: &str, stderr: &str) -> Vec<String> {
    let mut notices = Vec::new();
    for line in stdout.lines().chain(stderr.lines()) {
        let trimmed = line.trim();
        if let Some(pos) = trimmed.find("[ego-browser:notice]") {
            let notice = trimmed[pos..].trim().to_string();
            if !notice.is_empty() && !notices.iter().any(|existing| existing == &notice) {
                tracing::info!(
                    module = "BRW",
                    code = "BRW-040",
                    notice = %notice,
                    "Detected ego-browser runtime notice"
                );
                notices.push(notice);
            }
        }
    }
    notices
}

#[derive(Debug, Clone)]
pub struct EgoLiteConfig {
    pub binary_path: Option<PathBuf>,
    pub server_name: Option<String>,
    pub stale_ttl: Duration,
    pub max_spaces: usize,
    pub max_pages_per_space: usize,
    pub timeout_ms: u64,
    pub default_max_snapshot_chars: usize,
    pub capture_screenshot: bool,
    pub disable_auto_discovery: bool,
}

impl EgoLiteConfig {
    /// Test-isolated configuration that never auto-discovers a user-installed
    /// `ego-browser` binary from `$HOME`/`$PATH`/Homebrew.
    pub fn test_isolated() -> Self {
        Self {
            disable_auto_discovery: true,
            ..Self::default()
        }
    }
}

impl Default for EgoLiteConfig {
    fn default() -> Self {
        Self {
            binary_path: None,
            server_name: None,
            stale_ttl: Duration::from_secs(30 * 60),
            max_spaces: 8,
            max_pages_per_space: DEFAULT_MAX_PAGES_PER_SPACE,
            timeout_ms: DEFAULT_SCRIPT_TIMEOUT_MS,
            default_max_snapshot_chars: DEFAULT_MAX_SNAPSHOT_CHARS,
            capture_screenshot: false,
            disable_auto_discovery: false,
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
    pub(super) space_init_lock: Arc<Mutex<()>>,
    pub(super) page_locks: HashMap<String, Arc<Mutex<()>>>,
    pub(super) page_sem: Arc<Semaphore>,
    pub(super) allocated_pages: HashMap<String, OwnedSemaphorePermit>,
    pub(super) active_cancel_txs: HashMap<String, watch::Sender<bool>>,
    pub(super) pages_needing_state_probe: HashSet<String>,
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

/// Builds ordered platform-aware candidate paths for `ego-browser` (macOS, Linux, Windows).
pub fn candidate_ego_binary_paths(
    is_windows: bool,
    home: Option<&std::ffi::OsStr>,
    local_app_data: Option<&std::ffi::OsStr>,
    path_var: Option<&std::ffi::OsStr>,
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let bin_names: &[&str] = if is_windows {
        &["ego-browser.exe", "ego-browser.cmd", "ego-browser"]
    } else {
        &["ego-browser"]
    };

    if let Some(h) = home.filter(|v| !v.is_empty()) {
        let base = PathBuf::from(h).join(".local").join("bin");
        for name in bin_names {
            candidates.push(base.join(name));
        }
    }

    if is_windows {
        if let Some(lad) = local_app_data.filter(|v| !v.is_empty()) {
            let base = PathBuf::from(lad);
            for sub in ["ego-browser", "Programs/ego-browser"] {
                let dir = base.join(sub);
                for name in bin_names {
                    candidates.push(dir.join(name));
                }
            }
        }
    }

    if let Some(pv) = path_var {
        for dir in std::env::split_paths(pv) {
            if dir.as_os_str().is_empty() {
                continue;
            }
            for name in bin_names {
                candidates.push(dir.join(name));
            }
        }
    }

    if !is_windows {
        candidates.push(PathBuf::from("/opt/homebrew/bin/ego-browser"));
        candidates.push(PathBuf::from("/usr/local/bin/ego-browser"));
    }

    candidates
}

#[cfg(test)]
mod cross_platform_tests {
    use std::ffi::OsStr;
    use super::candidate_ego_binary_paths;

    #[test]
    fn ego_binary_candidates_include_windows_userprofile_localappdata_exe_and_cmd() {
        let win_paths = candidate_ego_binary_paths(
            true,
            Some(OsStr::new(r"C:\Users\Alice")),
            Some(OsStr::new(r"C:\Users\Alice\AppData\Local")),
            Some(OsStr::new("/mock-tools-dir")),
        );
        let rendered: Vec<String> = win_paths
            .iter()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .collect();
        assert!(rendered.iter().any(|p| p.ends_with(".local/bin/ego-browser.exe")));
        assert!(rendered.iter().any(|p| p.ends_with(".local/bin/ego-browser.cmd")));
        assert!(rendered.iter().any(|p| p.contains("AppData/Local") && p.ends_with("ego-browser.exe")));
        assert!(rendered.iter().any(|p| p.ends_with("/mock-tools-dir/ego-browser.exe")));
    }

    #[test]
    fn test_mode_never_auto_discovers_ego_browser_binary() {
        // Even if the host has ego-browser installed in PATH/HOME/Homebrew,
        // test config must not auto-discover it unless binary_path or EGO_BROWSER_BIN is explicitly provided.
        if std::env::var_os("EGO_BROWSER_BIN").is_some() {
            return;
        }
        let cfg = super::EgoLiteConfig::default();
        let err = super::resolve_binary_for_config(&cfg)
            .expect_err("test mode without EGO_BROWSER_BIN must not auto-discover host ego-browser");
        assert_eq!(
            err.code(),
            "BRW-050",
            "expected BRW-050 in test mode without explicit EGO_BROWSER_BIN, got: {err}"
        );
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

    let test_mode_env = matches!(std::env::var("NOEXP_TEST_MODE"), Ok(ref v) if v == "1");
    if config.disable_auto_discovery || cfg!(test) || test_mode_env {
        return Err(AppError::coded(
            "BRW-050",
            ErrorClass::UserFixable,
            "ego-browser auto-discovery is disabled in test mode; set EGO_BROWSER_BIN explicitly",
        ));
    }

    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let local_app_data = std::env::var_os("LOCALAPPDATA");
    let path_var = std::env::var_os("PATH");

    for candidate in candidate_ego_binary_paths(
        cfg!(windows),
        home.as_deref(),
        local_app_data.as_deref(),
        path_var.as_deref(),
    ) {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }

    Err(AppError::Browser(
        "ego-browser binary not found (checked EGO_BROWSER_BIN, HOME/USERPROFILE/.local/bin, LOCALAPPDATA, PATH, /opt/homebrew/bin, and /usr/local/bin)"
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

    /// Returns the cached `ego-browser --version` string if probed.
    pub async fn cached_version(&self) -> Option<String> {
        self.cached_version.read().await.clone()
    }

    /// Returns the tracked TaskSpace ownership state for `space_id`.
    #[cfg(test)]
    pub(crate) async fn space_control_state(&self, space_id: &str) -> Option<BrowserControlState> {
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
                        ) && !matches!(
                            s.control_state,
                            BrowserControlState::HandedOff | BrowserControlState::User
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
                notice: None,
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
                    space_init_lock: Arc::new(Mutex::new(())),
                    page_locks: HashMap::new(),
                    page_sem: Arc::new(Semaphore::new(self.config.max_pages_per_space.max(1))),
                    allocated_pages: HashMap::new(),
                    active_cancel_txs: HashMap::new(),
                    pages_needing_state_probe: HashSet::new(),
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
    #[cfg(test)]
    pub(crate) async fn release_spaces_for_conversation(&self, conversation_id: &str) -> usize {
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
                ) && !matches!(
                    space.control_state,
                    BrowserControlState::HandedOff | BrowserControlState::User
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
    ) -> Result<ScriptRunOutput, AppError> {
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
        let notices = extract_ego_notices(&stdout, &stderr);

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

        Ok(ScriptRunOutput { result_stream: super::script::result_stream(stdout, stderr), notices })
    }
}


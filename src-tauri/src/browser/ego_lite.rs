use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use chrono::Utc;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::{Mutex, RwLock};
use uuid::Uuid;

use crate::browser::script::{
    build_finish_script, build_handoff_script, last_requested_snapshot_limit,
    parse_ego_script_output, DEFAULT_SUMMARY_CHARS,
};
pub use crate::browser::script::{
    build_compound_script, clean_and_truncate_snapshot, summarize_snapshot,
    DEFAULT_MAX_SNAPSHOT_CHARS,
};
use crate::browser::BrowserDriver;
use crate::error::{AppError, AppResult};
use crate::models::{BrowserAction, BrowserExecResult, BrowserSpaceState, BrowserSpaceStatus};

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

struct ManagedSpace {
    state: BrowserSpaceState,
    ego_task_space_id: Option<i64>,
    ego_space_name: String,
    page_label: String,
    last_activity: Instant,
    exec_lock: Arc<Mutex<()>>,
}

/// Production driver backed by the locally installed `ego-browser` binary.
/// Reuses the user's logged-in Ego Lite profile/cookies and isolates concurrent
/// work via per-Space TaskSpaces and per-Space async execution locks.
#[derive(Clone)]
pub struct EgoLiteDriver {
    config: EgoLiteConfig,
    spaces: Arc<RwLock<HashMap<String, ManagedSpace>>>,
}

impl Default for EgoLiteDriver {
    fn default() -> Self {
        Self::new(EgoLiteConfig::default())
    }
}

impl EgoLiteDriver {
    pub fn new(config: EgoLiteConfig) -> Self {
        Self {
            config,
            spaces: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn config(&self) -> &EgoLiteConfig {
        &self.config
    }

    /// Resolves the local `ego-browser` binary without panicking.
    /// Priority: explicit config -> `EGO_BROWSER_BIN` -> `$HOME/.local/bin/ego-browser`
    /// -> `PATH` -> macOS GUI bundle fallbacks (`/opt/homebrew/bin/ego-browser`, `/usr/local/bin/ego-browser`).
    pub fn resolve_binary_path(&self) -> Result<PathBuf, AppError> {
        if let Some(explicit) = &self.config.binary_path {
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
                    if let Some(ego_id) = space.ego_task_space_id {
                        ego_ids_to_close.push(ego_id);
                    }
                }
            }
            for id in &stale_ids {
                guard.remove(id);
            }
        }

        for ego_id in ego_ids_to_close {
            let _ = self.finish_ego_space_best_effort(ego_id).await;
        }

        stale_ids.len()
    }

    /// Hands off an active Ego Lite TaskSpace to the user (e.g., for CAPTCHA/2FA/login)
    /// and marks the space as `AwaitingApproval`.
    pub async fn hand_off_space(&self, space_id: &str) -> Result<(), AppError> {
        let ego_id = {
            let mut guard = self.spaces.write().await;
            let space = guard
                .get_mut(space_id)
                .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
            space.state.status = BrowserSpaceStatus::AwaitingApproval;
            space.state.updated_at = Utc::now().to_rfc3339();
            space.last_activity = Instant::now();
            space.ego_task_space_id
        };

        if let Some(id) = ego_id {
            let script = build_handoff_script(id);
            self.run_node_script(&script).await?;
        }
        Ok(())
    }

    /// Probes the local `ego-browser --version` binary to verify availability and runtime version.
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
        if summary.is_empty() {
            Ok("ego-browser ready".to_string())
        } else {
            Ok(summary)
        }
    }

    async fn finish_ego_space_best_effort(&self, ego_space_id: i64) -> Result<(), AppError> {
        let script = build_finish_script(ego_space_id);
        self.run_node_script(&script).await.map(|_| ())
    }

    async fn run_node_script(&self, script: &str) -> Result<String, AppError> {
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
        let output = tokio::time::timeout(
            Duration::from_millis(timeout_ms),
            child.wait_with_output(),
        )
        .await
        .map_err(|_| {
            AppError::Browser(format!(
                "ego-browser command timed out after {timeout_ms}ms"
            ))
        })?
        .map_err(|err| {
            AppError::Browser(format!("Failed waiting for ego-browser process: {err}"))
        })?;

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

#[async_trait]
impl BrowserDriver for EgoLiteDriver {
    async fn allocate_space(
        &self,
        conversation_id: Option<String>,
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
                        evicted_ego_id = removed.ego_task_space_id;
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
                    ego_space_name: format!("prism-{space_id}"),
                    page_label: "p1".to_string(),
                    last_activity: Instant::now(),
                    exec_lock: Arc::new(Mutex::new(())),
                },
            );

            state
        };

        if let Some(ego_id) = evicted_ego_id {
            let _ = self.finish_ego_space_best_effort(ego_id).await;
        }

        Ok(state)
    }

    async fn release_space(&self, space_id: &str) -> Result<bool, AppError> {
        let removed = {
            let mut guard = self.spaces.write().await;
            guard.remove(space_id)
        };

        let Some(space) = removed else {
            return Ok(false);
        };

        if let Some(ego_id) = space.ego_task_space_id {
            let _ = self.finish_ego_space_best_effort(ego_id).await;
        }

        Ok(true)
    }

    async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, AppError> {
        self.reclaim_stale_spaces().await;
        let guard = self.spaces.read().await;
        let mut list: Vec<BrowserSpaceState> =
            guard.values().map(|space| space.state.clone()).collect();
        list.sort_by(|a, b| a.updated_at.cmp(&b.updated_at).then(a.space_id.cmp(&b.space_id)));
        Ok(list)
    }

    async fn set_space_status(
        &self,
        space_id: &str,
        status: BrowserSpaceStatus,
    ) -> Result<(), AppError> {
        let mut guard = self.spaces.write().await;
        let space = guard
            .get_mut(space_id)
            .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
        space.state.status = status;
        space.state.updated_at = Utc::now().to_rfc3339();
        space.last_activity = Instant::now();
        Ok(())
    }

    async fn health_check(&self) -> Result<String, AppError> {
        EgoLiteDriver::health_check(self).await
    }

    async fn execute_compound_actions(
        &self,
        space_id: &str,
        actions: &[BrowserAction],
        task_done_cleanup: bool,
    ) -> Result<BrowserExecResult, AppError> {
        if actions.is_empty() {
            return Err(AppError::InvalidInput(
                "Browser action list cannot be empty".to_string(),
            ));
        }

        let exec_lock = {
            let guard = self.spaces.read().await;
            let space = guard
                .get(space_id)
                .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
            if space.state.status == BrowserSpaceStatus::Closed {
                return Err(AppError::Browser(format!(
                    "Browser space {space_id} is closed"
                )));
            }
            Arc::clone(&space.exec_lock)
        };

        let _space_guard = exec_lock.lock().await;

        let (target_space_id, space_name, page_label) = {
            let mut guard = self.spaces.write().await;
            let space = guard
                .get_mut(space_id)
                .ok_or_else(|| AppError::NotFound(format!("Browser space {space_id} not found")))?;
            space.state.status = BrowserSpaceStatus::Busy;
            space.state.updated_at = Utc::now().to_rfc3339();
            space.last_activity = Instant::now();
            (
                space.ego_task_space_id,
                space.ego_space_name.clone(),
                space.page_label.clone(),
            )
        };

        let script = build_compound_script(
            target_space_id,
            &space_name,
            &page_label,
            actions,
            self.config.capture_screenshot,
            self.config.timeout_ms,
        )?;

        let run_outcome = self.run_node_script(&script).await;
        let parsed = match run_outcome.and_then(|stdout| parse_ego_script_output(&stdout)) {
            Ok(out) => out,
            Err(err) => {
                // Always restore space status from Busy -> Idle on failure so it is never wedged.
                let mut guard = self.spaces.write().await;
                if let Some(space) = guard.get_mut(space_id) {
                    if space.state.status == BrowserSpaceStatus::Busy {
                        space.state.status = BrowserSpaceStatus::Idle;
                    }
                    space.state.updated_at = Utc::now().to_rfc3339();
                    space.last_activity = Instant::now();
                }
                return Err(err);
            }
        };

        let max_chars = parsed
            .requested_max_chars
            .or_else(|| last_requested_snapshot_limit(actions))
            .unwrap_or(self.config.default_max_snapshot_chars)
            .max(64);

        let combined_snapshot = clean_and_truncate_snapshot(&parsed.snapshot, max_chars);

        let mut step_logs = parsed.step_logs;
        if task_done_cleanup {
            step_logs.push("cleanup: burn-after-reading snapshot state cleared".to_string());
        }

        {
            let mut guard = self.spaces.write().await;
            if let Some(space) = guard.get_mut(space_id) {
                if let Some(ego_id) = parsed.task_space_id {
                    space.ego_task_space_id = Some(ego_id);
                }
                if let Some(label) = parsed.page_label {
                    if !label.is_empty() {
                        space.page_label = label;
                    }
                }
                space.state.url = parsed.url.clone();
                space.state.title = parsed.title.clone();
                space.state.status = BrowserSpaceStatus::Idle;
                space.state.updated_at = Utc::now().to_rfc3339();
                space.last_activity = Instant::now();

                // Burn-after-reading cleanup: drop heavy cached snapshot & screenshot payloads
                // once the task finishes so subsequent turns don't bloat context tokens.
                if task_done_cleanup {
                    space.state.last_snapshot_summary = None;
                    space.state.screenshot_base64 = None;
                } else {
                    space.state.last_snapshot_summary =
                        Some(summarize_snapshot(&combined_snapshot, DEFAULT_SUMMARY_CHARS));
                    space.state.screenshot_base64 = parsed.screenshot_base64.clone();
                }
            }
        }

        Ok(BrowserExecResult {
            space_id: space_id.to_string(),
            url: parsed.url,
            title: parsed.title,
            semantic_snapshot: combined_snapshot,
            screenshot_base64: parsed.screenshot_base64,
            cleaned_up: task_done_cleanup,
            step_logs,
        })
    }
}

// --- Deterministic MockBrowserDriver for headless unit & integration tests ---

struct MockSpace {
    state: BrowserSpaceState,
    last_activity: Instant,
    filled_values: HashMap<String, String>,
}

/// Deterministic in-memory `BrowserDriver` for headless tests and offline previews.
#[derive(Clone)]
pub struct MockBrowserDriver {
    stale_ttl: Duration,
    max_spaces: usize,
    spaces: Arc<RwLock<HashMap<String, MockSpace>>>,
    next_error: Arc<Mutex<Option<String>>>,
}

impl Default for MockBrowserDriver {
    fn default() -> Self {
        Self::new(Duration::from_secs(30 * 60), 8)
    }
}

impl MockBrowserDriver {
    pub fn new(stale_ttl: Duration, max_spaces: usize) -> Self {
        Self {
            stale_ttl,
            max_spaces: max_spaces.max(1),
            spaces: Arc::new(RwLock::new(HashMap::new())),
            next_error: Arc::new(Mutex::new(None)),
        }
    }

    pub async fn fail_next_with(&self, message: impl Into<String>) {
        let mut guard = self.next_error.lock().await;
        *guard = Some(message.into());
    }

    pub async fn reclaim_stale_spaces(&self) -> usize {
        let now = Instant::now();
        let mut guard = self.spaces.write().await;
        let stale: Vec<String> = guard
            .iter()
            .filter(|(_, s)| {
                matches!(
                    s.state.status,
                    BrowserSpaceStatus::Idle | BrowserSpaceStatus::Closed
                ) && now.duration_since(s.last_activity) >= self.stale_ttl
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in &stale {
            guard.remove(id);
        }
        stale.len()
    }

    pub async fn get_space(&self, space_id: &str) -> Option<BrowserSpaceState> {
        let guard = self.spaces.read().await;
        guard.get(space_id).map(|s| s.state.clone())
    }
}

#[async_trait]
impl BrowserDriver for MockBrowserDriver {
    async fn allocate_space(
        &self,
        conversation_id: Option<String>,
    ) -> Result<BrowserSpaceState, AppError> {
        self.reclaim_stale_spaces().await;
        let mut guard = self.spaces.write().await;

        if guard.len() >= self.max_spaces {
            let oldest = guard
                .iter()
                .filter(|(_, s)| {
                    matches!(
                        s.state.status,
                        BrowserSpaceStatus::Idle | BrowserSpaceStatus::Closed
                    )
                })
                .min_by_key(|(_, s)| s.last_activity)
                .map(|(id, _)| id.clone());
            if let Some(evict_id) = oldest {
                guard.remove(&evict_id);
            } else {
                return Err(AppError::Browser(format!(
                    "Maximum concurrent mock spaces ({}) reached",
                    self.max_spaces
                )));
            }
        }

        let raw_id = Uuid::new_v4().simple().to_string();
        let short_id = raw_id.get(..8).unwrap_or(&raw_id);
        let space_id = format!("mock-space-{short_id}");
        let state = BrowserSpaceState {
            space_id: space_id.clone(),
            conversation_id,
            url: "about:blank".to_string(),
            title: "Mock Space".to_string(),
            status: BrowserSpaceStatus::Idle,
            last_snapshot_summary: None,
            screenshot_base64: None,
            updated_at: Utc::now().to_rfc3339(),
        };

        guard.insert(
            space_id,
            MockSpace {
                state: state.clone(),
                last_activity: Instant::now(),
                filled_values: HashMap::new(),
            },
        );
        Ok(state)
    }

    async fn release_space(&self, space_id: &str) -> Result<bool, AppError> {
        let mut guard = self.spaces.write().await;
        Ok(guard.remove(space_id).is_some())
    }

    async fn list_spaces(&self) -> Result<Vec<BrowserSpaceState>, AppError> {
        self.reclaim_stale_spaces().await;
        let guard = self.spaces.read().await;
        let mut list: Vec<BrowserSpaceState> = guard.values().map(|s| s.state.clone()).collect();
        list.sort_by(|a, b| a.updated_at.cmp(&b.updated_at).then(a.space_id.cmp(&b.space_id)));
        Ok(list)
    }

    async fn set_space_status(
        &self,
        space_id: &str,
        status: BrowserSpaceStatus,
    ) -> Result<(), AppError> {
        let mut guard = self.spaces.write().await;
        let space = guard
            .get_mut(space_id)
            .ok_or_else(|| AppError::NotFound(format!("Mock browser space {space_id} not found")))?;
        space.state.status = status;
        space.state.updated_at = Utc::now().to_rfc3339();
        space.last_activity = Instant::now();
        Ok(())
    }

    async fn health_check(&self) -> Result<String, AppError> {
        Ok("mock-ego-browser ready".to_string())
    }

    async fn execute_compound_actions(
        &self,
        space_id: &str,
        actions: &[BrowserAction],
        task_done_cleanup: bool,
    ) -> Result<BrowserExecResult, AppError> {
        if actions.is_empty() {
            return Err(AppError::InvalidInput(
                "Browser action list cannot be empty".to_string(),
            ));
        }

        if let Some(err_msg) = self.next_error.lock().await.take() {
            return Err(AppError::Browser(err_msg));
        }

        let mut guard = self.spaces.write().await;
        let space = guard
            .get_mut(space_id)
            .ok_or_else(|| AppError::NotFound(format!("Mock browser space {space_id} not found")))?;

        let mut step_logs = Vec::with_capacity(actions.len() + 1);
        let mut snapshot_limit = DEFAULT_MAX_SNAPSHOT_CHARS;

        for action in actions {
            match action {
                BrowserAction::Navigate { url } => {
                    space.state.url = url.clone();
                    space.state.title = format!("Page: {url}");
                    step_logs.push(format!("navigate: {url}"));
                }
                BrowserAction::Wait { selector, ms } => match (selector, ms) {
                    (Some(sel), _) => step_logs.push(format!("wait: selector {sel}")),
                    (None, Some(delay)) => step_logs.push(format!("wait: {delay}ms")),
                    (None, None) => step_logs.push("wait: load".to_string()),
                },
                BrowserAction::Fill { selector, value } => {
                    space.filled_values.insert(selector.clone(), value.clone());
                    step_logs.push(format!("fill: {selector}"));
                }
                BrowserAction::Click { selector } => {
                    step_logs.push(format!("click: {selector}"));
                }
                BrowserAction::Snapshot { max_chars } => {
                    if let Some(limit) = max_chars {
                        snapshot_limit = (*limit).max(64);
                    }
                    step_logs.push("snapshot: captured".to_string());
                }
            }
        }

        let mut raw_snapshot = format!(
            "document [url={}] [title={}]\n  main\n    heading \"{}\"",
            space.state.url, space.state.title, space.state.title
        );
        if !space.filled_values.is_empty() {
            let mut entries: Vec<(&String, &String)> = space.filled_values.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            for (sel, val) in entries {
                raw_snapshot.push_str(&format!("\n    textbox \"{sel}\" value=\"{val}\""));
            }
        }

        let semantic_snapshot = clean_and_truncate_snapshot(&raw_snapshot, snapshot_limit);
        let fake_screenshot = Some("bW9jay1wbmc=".to_string());

        space.state.status = BrowserSpaceStatus::Idle;
        space.state.updated_at = Utc::now().to_rfc3339();
        space.last_activity = Instant::now();

        if task_done_cleanup {
            space.state.last_snapshot_summary = None;
            space.state.screenshot_base64 = None;
            step_logs.push("cleanup: burn-after-reading snapshot state cleared".to_string());
        } else {
            space.state.last_snapshot_summary =
                Some(summarize_snapshot(&semantic_snapshot, DEFAULT_SUMMARY_CHARS));
            space.state.screenshot_base64 = fake_screenshot.clone();
        }

        Ok(BrowserExecResult {
            space_id: space_id.to_string(),
            url: space.state.url.clone(),
            title: space.state.title.clone(),
            semantic_snapshot,
            screenshot_base64: fake_screenshot,
            cleaned_up: task_done_cleanup,
            step_logs,
        })
    }
}


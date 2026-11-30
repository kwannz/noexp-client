use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::{Mutex, RwLock};
use uuid::Uuid;

use crate::browser::BrowserDriver;
use crate::error::{AppError, AppResult};
use crate::models::{BrowserAction, BrowserExecResult, BrowserSpaceState, BrowserSpaceStatus};

pub const DEFAULT_MAX_SNAPSHOT_CHARS: usize = 4_000;
pub const DEFAULT_SCRIPT_TIMEOUT_MS: u64 = 30_000;
const DEFAULT_SUMMARY_CHARS: usize = 240;
const RESULT_SENTINEL: &str = "__PRISM_EGO_RESULT__:";
const DEFAULT_WAIT_MS: u64 = 10_000;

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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompoundScriptInput<'a> {
    target_space_id: Option<i64>,
    space_name: &'a str,
    preferred_page_label: &'a str,
    actions: &'a [BrowserAction],
    capture_screenshot: bool,
    default_wait_ms: u64,
    timeout_ms: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EgoScriptOutput {
    task_space_id: Option<i64>,
    page_label: Option<String>,
    url: String,
    title: String,
    snapshot: String,
    screenshot_base64: Option<String>,
    #[serde(default)]
    step_logs: Vec<String>,
    #[serde(default)]
    eval_outputs: Vec<serde_json::Value>,
    requested_max_chars: Option<usize>,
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

        let mut combined_snapshot = clean_and_truncate_snapshot(&parsed.snapshot, max_chars);
        if !parsed.eval_outputs.is_empty() {
            let eval_summary: Vec<String> = parsed
                .eval_outputs
                .iter()
                .map(|val| match val {
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .collect();
            let eval_block = format!("\n[eval_js]\n{}", eval_summary.join("\n"));
            combined_snapshot = clean_and_truncate_snapshot(
                &format!("{combined_snapshot}{eval_block}"),
                max_chars,
            );
        }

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

/// Builds a single-shot ESM script for `ego-browser nodejs` using the verified v2.2.1 API.
pub fn build_compound_script(
    target_space_id: Option<i64>,
    space_name: &str,
    preferred_page_label: &str,
    actions: &[BrowserAction],
    capture_screenshot: bool,
    timeout_ms: u64,
) -> Result<String, AppError> {
    let effective_timeout_ms = timeout_ms.max(100);
    let input = CompoundScriptInput {
        target_space_id,
        space_name,
        preferred_page_label,
        actions,
        capture_screenshot,
        default_wait_ms: DEFAULT_WAIT_MS.min(effective_timeout_ms),
        timeout_ms: effective_timeout_ms,
    };
    let input_json = serde_json::to_string(&input)?;

    Ok(format!(
        r#"const INPUT = {input_json};
const withEvalTimeout = async (promise, ms) => {{
  let timer = null;
  try {{
    return await Promise.race([
      promise,
      new Promise((_, reject) => {{
        timer = setTimeout(() => reject(new Error(`eval_js timed out after ${{ms}}ms`)), ms);
      }}),
    ]);
  }} finally {{
    if (timer !== null) clearTimeout(timer);
  }}
}};

const existing = INPUT.targetSpaceId === null
  ? undefined
  : (await listTaskSpaces()).find((s) => s.id === INPUT.targetSpaceId);
const task = !existing
  ? await taskSpace(INPUT.spaceName)
  : existing.ownership === "user"
    ? await claimTaskSpace(INPUT.targetSpaceId)
    : existing.ownership === "agentDelegatedToUser"
      ? await takeOverTaskSpace(INPUT.targetSpaceId)
      : await taskSpace(INPUT.targetSpaceId);

const managedPages = await task.pages();
let page = managedPages.find((p) => p.label === INPUT.preferredPageLabel) ?? managedPages[0];
if (!page) {{
  const tabs = await task.tabs();
  if (tabs.length > 0) {{
    page = await task.adopt(tabs[0].page);
  }} else {{
    page = await task.newPage();
  }}
}}

const stepLogs = [];
const evalOutputs = [];
let snapshotText = "";
let explicitSnapshot = false;
let requestedMaxChars = null;
const evalGuardMs = Math.max(500, Math.min(INPUT.timeoutMs, 15000));

for (const action of INPUT.actions) {{
  switch (action.type) {{
    case "navigate":
      await page.goto(action.url, {{ timeout: INPUT.timeoutMs }});
      stepLogs.push(`navigate: ${{action.url}}`);
      break;
    case "wait":
      if (action.selector) {{
        await page.waitForSelector(action.selector, {{
          state: "visible",
          timeout: Math.min(action.ms ?? INPUT.defaultWaitMs, INPUT.timeoutMs),
        }});
        stepLogs.push(`wait: selector ${{action.selector}}`);
      }} else if (typeof action.ms === "number") {{
        const boundedDelay = Math.min(action.ms, INPUT.timeoutMs);
        await page.waitForTimeout(boundedDelay);
        stepLogs.push(`wait: ${{boundedDelay}}ms`);
      }} else {{
        await page.waitForLoadState();
        stepLogs.push("wait: load");
      }}
      break;
    case "fill":
      await page.fill(action.selector, action.value);
      stepLogs.push(`fill: ${{action.selector}}`);
      break;
    case "click":
      await page.click(action.selector);
      stepLogs.push(`click: ${{action.selector}}`);
      break;
    case "snapshot":
      snapshotText = String(await page.snapshot());
      explicitSnapshot = true;
      if (typeof action.max_chars === "number") {{
        requestedMaxChars = action.max_chars;
      }}
      stepLogs.push("snapshot: captured");
      break;
    case "eval_js": {{
      const evalResult = await withEvalTimeout(
        page.evaluate((code) => (0, eval)(code), action.script),
        evalGuardMs,
      );
      evalOutputs.push(evalResult ?? null);
      stepLogs.push("eval_js: ok");
      break;
    }}
    default:
      throw new Error(`Unsupported browser action: ${{action.type}}`);
  }}
}}

if (!explicitSnapshot) {{
  snapshotText = String(await page.snapshot());
  stepLogs.push("snapshot: auto");
}}

const url = String(await page.url());
const title = String(await page.title());
let screenshotBase64 = null;
if (INPUT.captureScreenshot) {{
  try {{
    const shotPath = await page.screenshot();
    const fs = await import("node:fs/promises");
    screenshotBase64 = (await fs.readFile(shotPath)).toString("base64");
    await fs.unlink(shotPath).catch(() => {{}});
  }} catch (shotErr) {{
    stepLogs.push(`screenshot: skipped (${{shotErr?.message ?? String(shotErr)}})`);
  }}
}}

console.log("{RESULT_SENTINEL}" + JSON.stringify({{
  taskSpaceId: task.spaceId,
  pageLabel: page.label,
  url,
  title,
  snapshot: snapshotText,
  screenshotBase64,
  stepLogs,
  evalOutputs,
  requestedMaxChars,
}}));
"#
    ))
}

fn build_finish_script(ego_space_id: i64) -> String {
    format!(
        r#"const existing = (await listTaskSpaces()).find((s) => s.id === {ego_space_id});
if (existing) {{
  const task = existing.ownership === "user"
    ? await claimTaskSpace({ego_space_id})
    : existing.ownership === "agentDelegatedToUser"
      ? await takeOverTaskSpace({ego_space_id})
      : await taskSpace({ego_space_id});
  await task.finish({{ keep: [] }});
}}
"#
    )
}

fn build_handoff_script(ego_space_id: i64) -> String {
    format!(
        r#"const existing = (await listTaskSpaces()).find((s) => s.id === {ego_space_id});
if (existing && existing.ownership !== "agentDelegatedToUser") {{
  const task = existing.ownership === "user"
    ? await claimTaskSpace({ego_space_id})
    : await taskSpace({ego_space_id});
  await task.handOff();
}}
"#
    )
}

fn parse_ego_script_output(stdout: &str) -> Result<EgoScriptOutput, AppError> {
    let payload = stdout
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix(RESULT_SENTINEL))
        .ok_or_else(|| {
            AppError::Browser(format!(
                "ego-browser output missing result sentinel; stdout: {}",
                truncate_chars(stdout.trim(), 240)
            ))
        })?;

    serde_json::from_str::<EgoScriptOutput>(payload).map_err(|err| {
        AppError::Browser(format!("Failed to parse ego-browser JSON output: {err}"))
    })
}

fn last_requested_snapshot_limit(actions: &[BrowserAction]) -> Option<usize> {
    actions.iter().rev().find_map(|action| match action {
        BrowserAction::Snapshot { max_chars } => *max_chars,
        _ => None,
    })
}

/// Cleans blank noise from semantic snapshots and safely truncates on UTF-8 char boundaries.
pub fn clean_and_truncate_snapshot(raw: &str, max_chars: usize) -> String {
    let mut lines = Vec::new();
    let mut prev_blank = false;

    for raw_line in raw.lines() {
        let trimmed_end = raw_line.trim_end();
        if trimmed_end.trim().is_empty() {
            if !prev_blank && !lines.is_empty() {
                lines.push("");
                prev_blank = true;
            }
        } else {
            lines.push(trimmed_end);
            prev_blank = false;
        }
    }

    while matches!(lines.last(), Some(last) if last.is_empty()) {
        lines.pop();
    }

    let cleaned = lines.join("\n");
    truncate_chars(&cleaned, max_chars)
}

/// Produces a single-line concise summary for `BrowserSpaceState.last_snapshot_summary`.
pub fn summarize_snapshot(snapshot: &str, max_chars: usize) -> String {
    let compact = snapshot
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    truncate_chars(&compact, max_chars)
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let total_chars = text.chars().count();
    if total_chars <= max_chars {
        return text.to_string();
    }

    let suffix = "\n...[snapshot truncated]";
    let suffix_len = suffix.chars().count();
    let keep = max_chars.saturating_sub(suffix_len);
    let prefix: String = text.chars().take(keep).collect();
    if keep == 0 {
        text.chars().take(max_chars).collect()
    } else {
        format!("{prefix}{suffix}")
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
        let mut eval_notes = Vec::new();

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
                BrowserAction::EvalJs { script } => {
                    eval_notes.push(format!("eval({script})"));
                    step_logs.push("eval_js: ok".to_string());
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
        if !eval_notes.is_empty() {
            raw_snapshot.push_str(&format!("\n[eval_js]\n{}", eval_notes.join("\n")));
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

#[cfg(test)]
mod tests {
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use tempfile::tempdir;

    use super::*;

    #[tokio::test]
    async fn multi_space_allocation_isolation_and_stale_reclamation() {
        let driver = MockBrowserDriver::new(Duration::from_millis(30), 2);

        let s1 = driver
            .allocate_space(Some("conv-1".to_string()))
            .await
            .expect("allocate space 1");
        let s2 = driver
            .allocate_space(Some("conv-2".to_string()))
            .await
            .expect("allocate space 2");

        assert_ne!(s1.space_id, s2.space_id);
        assert_eq!(driver.list_spaces().await.expect("list").len(), 2);

        // Mark s2 as awaiting approval so reclamation MUST protect it.
        driver
            .set_space_status(&s2.space_id, BrowserSpaceStatus::AwaitingApproval)
            .await
            .expect("set awaiting approval");

        tokio::time::sleep(Duration::from_millis(45)).await;

        let reclaimed = driver.reclaim_stale_spaces().await;
        assert_eq!(reclaimed, 1);

        let remaining = driver.list_spaces().await.expect("list after reclaim");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].space_id, s2.space_id);
        assert_eq!(remaining[0].status, BrowserSpaceStatus::AwaitingApproval);

        // Release remaining space cleanly.
        assert!(driver.release_space(&s2.space_id).await.expect("release"));
        assert!(!driver.release_space(&s2.space_id).await.expect("release twice"));
    }

    #[tokio::test]
    async fn compound_action_pipeline_and_burn_after_reading_cleanup() {
        let driver = MockBrowserDriver::default();
        let space = driver
            .allocate_space(Some("conv-research".to_string()))
            .await
            .expect("allocate");

        let actions = vec![
            BrowserAction::Navigate {
                url: "https://docs.rs/tokio".to_string(),
            },
            BrowserAction::Wait {
                selector: Some("input[name='search']".to_string()),
                ms: Some(3_000),
            },
            BrowserAction::Fill {
                selector: "input[name='search']".to_string(),
                value: "oneshot".to_string(),
            },
            BrowserAction::Click {
                selector: "button[type='submit']".to_string(),
            },
            BrowserAction::Snapshot {
                max_chars: Some(1_000),
            },
            BrowserAction::EvalJs {
                script: "document.title".to_string(),
            },
        ];

        // Round 1: task_done_cleanup = false -> caches summary & screenshot in space state.
        let r1 = driver
            .execute_compound_actions(&space.space_id, &actions, false)
            .await
            .expect("execute round 1");
        assert_eq!(r1.url, "https://docs.rs/tokio");
        assert!(!r1.cleaned_up);
        assert!(r1.semantic_snapshot.contains("oneshot"));
        assert!(r1.semantic_snapshot.contains("[eval_js]"));
        assert_eq!(r1.step_logs.len(), 6);

        let cached_state = driver.get_space(&space.space_id).await.expect("space exists");
        assert!(cached_state.last_snapshot_summary.is_some());
        assert!(cached_state.screenshot_base64.is_some());

        // Round 2: task_done_cleanup = true -> returns final snapshot but clears heavy cached state.
        let r2 = driver
            .execute_compound_actions(
                &space.space_id,
                &[BrowserAction::Snapshot {
                    max_chars: Some(500),
                }],
                true,
            )
            .await
            .expect("execute round 2");
        assert!(r2.cleaned_up);
        assert!(!r2.semantic_snapshot.is_empty());
        assert!(r2
            .step_logs
            .iter()
            .any(|log| log.contains("burn-after-reading")));

        let cleaned_state = driver
            .get_space(&space.space_id)
            .await
            .expect("space still exists");
        assert!(cleaned_state.last_snapshot_summary.is_none());
        assert!(cleaned_state.screenshot_base64.is_none());
    }

    #[test]
    fn snapshot_cleaner_handles_whitespace_and_utf8_truncation() {
        let noisy = "\n\n  heading \"Prism 中文\"   \n\n\n\n  button \"Search\"  \n\n";
        let cleaned = clean_and_truncate_snapshot(noisy, 500);
        assert_eq!(cleaned, "  heading \"Prism 中文\"\n\n  button \"Search\"");

        let long_cjk = "人工智能浏览器工作区".repeat(40);
        let truncated = clean_and_truncate_snapshot(&long_cjk, 80);
        assert!(truncated.ends_with("...[snapshot truncated]"));
        assert!(truncated.chars().count() <= 80);
    }

    #[tokio::test]
    async fn ego_lite_driver_reports_typed_error_when_binary_unavailable() {
        let dir = tempdir().expect("tempdir");
        let missing = dir.path().join("nonexistent-ego-browser");
        let driver = EgoLiteDriver::new(EgoLiteConfig {
            binary_path: Some(missing),
            ..EgoLiteConfig::default()
        });

        let space = driver.allocate_space(None).await.expect("allocate space");
        let err = driver
            .execute_compound_actions(
                &space.space_id,
                &[BrowserAction::Navigate {
                    url: "https://example.com".to_string(),
                }],
                false,
            )
            .await
            .expect_err("should fail cleanly");

        assert!(matches!(err, AppError::Browser(_)));

        // Space status must be restored back to Idle after a failed execution.
        let spaces = driver.list_spaces().await.expect("list spaces");
        assert_eq!(spaces[0].status, BrowserSpaceStatus::Idle);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ego_lite_driver_subprocess_compound_protocol_and_cleanup() {
        let dir = tempdir().expect("tempdir");
        let fake_bin = dir.path().join("fake-ego-browser");
        let log_file = dir.path().join("invocations.log");

        let script = format!(
            r#"#!/bin/sh
echo "ARGS:$*" >> "{log}"
STDIN_DATA=$(cat)
if echo "$STDIN_DATA" | grep -q "task.finish"; then
  echo "FINISHED" >> "{log}"
  exit 0
fi
echo "[ego-browser:notice] optional notice line"
printf '%s\n' '__PRISM_EGO_RESULT__:{{"taskSpaceId":42,"pageLabel":"p1","url":"https://example.com/docs","title":"Example Docs","snapshot":"heading \"Example Docs\"\n\n\nlink \"API\"","screenshotBase64":null,"stepLogs":["navigate: https://example.com/docs","snapshot: captured"],"evalOutputs":["ok-eval"],"requestedMaxChars":200}}'
"#,
            log = log_file.display()
        );
        fs::write(&fake_bin, script).expect("write fake bin");
        let mut perms = fs::metadata(&fake_bin).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&fake_bin, perms).expect("chmod");

        let driver = EgoLiteDriver::new(EgoLiteConfig {
            binary_path: Some(fake_bin),
            server_name: Some("prism-test".to_string()),
            ..EgoLiteConfig::default()
        });

        let space = driver
            .allocate_space(Some("conv-ego".to_string()))
            .await
            .expect("allocate");

        let result = driver
            .execute_compound_actions(
                &space.space_id,
                &[
                    BrowserAction::Navigate {
                        url: "https://example.com/docs".to_string(),
                    },
                    BrowserAction::Snapshot {
                        max_chars: Some(200),
                    },
                ],
                true,
            )
            .await
            .expect("execute via fake ego-browser");

        assert_eq!(result.url, "https://example.com/docs");
        assert_eq!(result.title, "Example Docs");
        assert!(result.cleaned_up);
        assert!(result.semantic_snapshot.contains("Example Docs"));
        assert!(result.semantic_snapshot.contains("ok-eval"));

        // Verify burn-after-reading cleared cached summary in pool.
        let listed = driver.list_spaces().await.expect("list");
        assert_eq!(listed.len(), 1);
        assert!(listed[0].last_snapshot_summary.is_none());

        // Release space should invoke task.finish({ keep: [] }) for numeric taskSpaceId 42.
        assert!(driver.release_space(&space.space_id).await.expect("release"));

        let log_contents = fs::read_to_string(&log_file).expect("read log");
        assert!(log_contents.contains("--ego-server-name=prism-test nodejs"));
        assert!(log_contents.contains("FINISHED"));
    }

    #[test]
    fn default_config_enables_screenshots_and_bounded_timeout() {
        let cfg = EgoLiteConfig::default();
        assert!(cfg.capture_screenshot);
        assert_eq!(cfg.timeout_ms, DEFAULT_SCRIPT_TIMEOUT_MS);
        assert_eq!(cfg.timeout_ms, 30_000);

        let script = build_compound_script(
            None,
            "prism-test",
            "p1",
            &[BrowserAction::EvalJs {
                script: "document.title".to_string(),
            }],
            cfg.capture_screenshot,
            cfg.timeout_ms,
        )
        .expect("build script");
        assert!(script.contains("\"captureScreenshot\":true"));
        assert!(script.contains("\"timeoutMs\":30000"));
        assert!(script.contains("withEvalTimeout"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn ego_lite_driver_health_check_screenshot_cleanup_and_timeout() {
        let dir = tempdir().expect("tempdir");

        // 1. health_check & screenshot retention / burn-after-reading cleanup
        let fake_bin = dir.path().join("fake-ego-health-shot");
        let script = r#"#!/bin/sh
if [ "$1" = "--version" ]; then
  echo "ego-browser 0.6.3.17"
  echo "  chromium 156.0.8078.96"
  exit 0
fi
cat >/dev/null
printf '%s\n' '__PRISM_EGO_RESULT__:{"taskSpaceId":7,"pageLabel":"p1","url":"https://example.com","title":"Example","snapshot":"heading \"Example\"","screenshotBase64":"aW1hZ2UtZGF0YQ==","stepLogs":["navigate: https://example.com"],"evalOutputs":[],"requestedMaxChars":null}'
"#;
        fs::write(&fake_bin, script).expect("write fake bin");
        let mut perms = fs::metadata(&fake_bin).expect("meta").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&fake_bin, perms).expect("chmod");

        let driver = EgoLiteDriver::new(EgoLiteConfig {
            binary_path: Some(fake_bin),
            ..EgoLiteConfig::default()
        });

        let version = driver.health_check().await.expect("health check ok");
        assert!(version.contains("ego-browser 0.6.3.17"));
        assert!(version.contains("chromium 156.0.8078.96"));

        let space = driver.allocate_space(None).await.expect("allocate");

        // task_done_cleanup = false -> screenshot & summary cached on space state
        let r1 = driver
            .execute_compound_actions(
                &space.space_id,
                &[BrowserAction::Navigate {
                    url: "https://example.com".to_string(),
                }],
                false,
            )
            .await
            .expect("round 1");
        assert_eq!(r1.screenshot_base64.as_deref(), Some("aW1hZ2UtZGF0YQ=="));
        let listed_r1 = driver.list_spaces().await.expect("list r1");
        assert_eq!(
            listed_r1[0].screenshot_base64.as_deref(),
            Some("aW1hZ2UtZGF0YQ==")
        );
        assert!(listed_r1[0].last_snapshot_summary.is_some());

        // task_done_cleanup = true -> screenshot still returned in result, cleared from space state
        let r2 = driver
            .execute_compound_actions(
                &space.space_id,
                &[BrowserAction::Snapshot { max_chars: None }],
                true,
            )
            .await
            .expect("round 2");
        assert!(r2.cleaned_up);
        assert_eq!(r2.screenshot_base64.as_deref(), Some("aW1hZ2UtZGF0YQ=="));
        let listed_r2 = driver.list_spaces().await.expect("list r2");
        assert!(listed_r2[0].screenshot_base64.is_none());
        assert!(listed_r2[0].last_snapshot_summary.is_none());

        // 2. Bounded timeout_ms aborts hung subprocess and restores Idle status
        let slow_bin = dir.path().join("fake-ego-slow");
        let slow_script = "#!/bin/sh\ncat >/dev/null\nsleep 5\n";
        fs::write(&slow_bin, slow_script).expect("write slow bin");
        let mut slow_perms = fs::metadata(&slow_bin).expect("slow meta").permissions();
        slow_perms.set_mode(0o755);
        fs::set_permissions(&slow_bin, slow_perms).expect("chmod slow");

        let slow_driver = EgoLiteDriver::new(EgoLiteConfig {
            binary_path: Some(slow_bin),
            timeout_ms: 150,
            ..EgoLiteConfig::default()
        });
        let slow_space = slow_driver.allocate_space(None).await.expect("slow alloc");
        let timeout_err = slow_driver
            .execute_compound_actions(
                &slow_space.space_id,
                &[BrowserAction::Snapshot { max_chars: None }],
                false,
            )
            .await
            .expect_err("must time out");
        assert!(matches!(timeout_err, AppError::Browser(ref msg) if msg.contains("timed out")));

        let slow_spaces = slow_driver.list_spaces().await.expect("list slow");
        assert_eq!(slow_spaces[0].status, BrowserSpaceStatus::Idle);
    }
}

use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::models::BrowserAction;

pub const DEFAULT_MAX_SNAPSHOT_CHARS: usize = 4_000;
pub(crate) const DEFAULT_SUMMARY_CHARS: usize = 240;
const RESULT_SENTINEL: &str = "__PRISM_EGO_RESULT__:";
const DEFAULT_WAIT_MS: u64 = 10_000;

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
pub(crate) struct EgoScriptOutput {
    pub(crate) task_space_id: Option<i64>,
    pub(crate) page_label: Option<String>,
    pub(crate) url: String,
    pub(crate) title: String,
    pub(crate) snapshot: String,
    pub(crate) screenshot_base64: Option<String>,
    #[serde(default)]
    pub(crate) step_logs: Vec<String>,
    pub(crate) requested_max_chars: Option<usize>,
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
let snapshotText = "";
let explicitSnapshot = false;
let requestedMaxChars = null;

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
  requestedMaxChars,
}}));
"#
    ))
}

pub(crate) fn build_finish_script(ego_space_id: i64) -> String {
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

pub(crate) fn build_handoff_script(ego_space_id: i64) -> String {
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

pub(crate) fn parse_ego_script_output(stdout: &str) -> Result<EgoScriptOutput, AppError> {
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

pub(crate) fn last_requested_snapshot_limit(actions: &[BrowserAction]) -> Option<usize> {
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

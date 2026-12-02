use serde::{Deserialize, Serialize};

use crate::ego::ego_lite::compute_step_timeout_ms;
use kernel::{AppError, BrowserAction, BrowserProfileInfo, ErrorClass};

pub const DEFAULT_MAX_SNAPSHOT_CHARS: usize = 4_000;
pub(crate) const DEFAULT_SUMMARY_CHARS: usize = 240;
pub const TAB_URL_STEP_LOG_PREFIX: &str = "tab_url: ";
pub const RESULT_SENTINEL: &str = "__NOEXP_EGO_RESULT__:";
const DEFAULT_WAIT_MS: u64 = 10_000;
pub(super) const ONBOARDING_REQUIRED: &str = "BRW-051";

/// Official runtime probe: execute constant Node.js, without inspecting profiles or pages.
pub(super) fn build_runtime_probe_script(nonce: &str) -> Result<String, AppError> {
    Ok(format!(
        "console.log(\"{RESULT_SENTINEL}\" + JSON.stringify({}));",
        serde_json::to_string(nonce)?
    ))
}

pub(super) fn runtime_setup_error(stream: &str) -> Option<AppError> {
    stream
        .lines()
        .any(|line| {
            line.trim()
                .starts_with("Please complete the onboarding process first.")
        })
        .then(|| {
            AppError::coded(
                ONBOARDING_REQUIRED,
                ErrorClass::UserFixable,
                "Complete ego lite onboarding in its own window, then retry in noexp.",
            )
        })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompoundScriptInput<'a> {
    target_space_id: Option<i64>,
    space_name: &'a str,
    profile_id: Option<&'a str>,
    preferred_page_label: &'a str,
    actions: &'a [BrowserAction],
    capture_screenshot: bool,
    probe_state_first: bool,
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
    #[serde(default)]
    pub(crate) ownership: Option<String>,
    #[serde(default)]
    pub(crate) user_took_over: bool,
    #[serde(default)]
    pub(crate) tab_urls: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EgoHandOffOutput {
    #[serde(default)]
    pub(crate) url: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EgoTakeOverOutput {
    #[serde(default)]
    pub(crate) url: String,
    #[serde(default)]
    pub(crate) title: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EgoProfilesOutput {
    #[serde(default)]
    pub(crate) profiles: Vec<BrowserProfileInfo>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EgoNewPageOutput {
    pub(crate) task_space_id: Option<i64>,
    pub(crate) page_label: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EgoClosePageOutput {
    #[serde(default)]
    pub(crate) closed: bool,
}

/// Allocates a new isolated page (`task.newPage()`) inside an existing or newly created space (M14).
pub(crate) fn build_new_page_script(
    target_space_id: Option<i64>,
    space_name: &str,
    profile_id: Option<&str>,
) -> Result<String, AppError> {
    let payload = serde_json::json!({
        "targetSpaceId": target_space_id,
        "spaceName": space_name,
        "profileId": profile_id.map(str::trim).filter(|s| !s.is_empty()),
    });
    let payload_json = serde_json::to_string(&payload)?;
    Ok(format!(
        r#"// NOEXP_OP:NEW_PAGE
const INPUT = {payload_json};
const existing = INPUT.targetSpaceId === null
  ? undefined
  : (await listTaskSpaces()).find((s) => s.id === INPUT.targetSpaceId);
const task = !existing
  ? (INPUT.profileId
      ? await taskSpace(INPUT.spaceName, {{ profileId: INPUT.profileId }})
      : await taskSpace(INPUT.spaceName))
  : await taskSpace(INPUT.targetSpaceId);
const page = await task.newPage();
console.log("{RESULT_SENTINEL}" + JSON.stringify({{
  taskSpaceId: task.spaceId,
  pageLabel: page.label,
}}));
"#
    ))
}

/// Closes a single agent-created page (`page.close()`) inside an existing space without closing the space (M14).
pub(crate) fn build_close_page_script(
    ego_space_id: i64,
    page_label: &str,
) -> Result<String, AppError> {
    let payload = serde_json::json!({
        "egoSpaceId": ego_space_id,
        "pageLabel": page_label,
    });
    let payload_json = serde_json::to_string(&payload)?;
    Ok(format!(
        r#"// NOEXP_OP:CLOSE_PAGE
const INPUT = {payload_json};
const existing = (await listTaskSpaces()).find((s) => s.id === INPUT.egoSpaceId);
let closed = false;
if (existing && existing.ownership === "agent") {{
  const task = await taskSpace(INPUT.egoSpaceId);
  const pages = await task.pages();
  const target = pages.find((p) => p.label === INPUT.pageLabel);
  if (target) {{
    await target.close();
    closed = true;
  }}
}}
console.log("{RESULT_SENTINEL}" + JSON.stringify({{
  closed,
  pageLabel: INPUT.pageLabel,
}}));
"#
    ))
}

/// Builds the single-shot ESM script for `ego-browser nodejs` (verified v2.2.1 API) with
/// optional `profileId` isolation (Section 6.7 / M14), merged preamble (`page.info()`, single
/// `task.tabs()`), inner step timeout strictly less than process timeout, explicit-only screenshot capture,
/// and optional post-timeout state probe (M14).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_compound_script_for_page(
    target_space_id: Option<i64>,
    space_name: &str,
    profile_id: Option<&str>,
    preferred_page_label: &str,
    actions: &[BrowserAction],
    capture_screenshot: bool,
    probe_state_first: bool,
    process_timeout_ms: u64,
) -> Result<String, AppError> {
    let step_timeout_ms = compute_step_timeout_ms(process_timeout_ms);
    let input = CompoundScriptInput {
        target_space_id,
        space_name,
        profile_id: profile_id.map(str::trim).filter(|s| !s.is_empty()),
        preferred_page_label,
        actions,
        capture_screenshot,
        probe_state_first,
        default_wait_ms: DEFAULT_WAIT_MS.min(step_timeout_ms),
        timeout_ms: step_timeout_ms,
    };
    let input_json = serde_json::to_string(&input)?;

    Ok(format!(
        r#"const INPUT = {input_json};

const existing = INPUT.targetSpaceId === null
  ? undefined
  : (await listTaskSpaces()).find((s) => s.id === INPUT.targetSpaceId);

if (existing && existing.ownership === "user") {{
  console.log("{RESULT_SENTINEL}" + JSON.stringify({{
    taskSpaceId: existing.id,
    pageLabel: INPUT.preferredPageLabel,
    url: "",
    title: "",
    snapshot: "",
    screenshotBase64: null,
    stepLogs: ["ownership: user took over TaskSpace"],
    requestedMaxChars: null,
    ownership: "user",
    userTookOver: true,
    tabUrls: [],
  }}));
  process.exit(0);
}}

if (existing && existing.ownership === "agentDelegatedToUser") {{
  console.log("{RESULT_SENTINEL}" + JSON.stringify({{
    taskSpaceId: existing.id,
    pageLabel: INPUT.preferredPageLabel,
    url: "",
    title: "",
    snapshot: "",
    screenshotBase64: null,
    stepLogs: ["ownership: TaskSpace is handed off to user; awaiting next-turn resume"],
    requestedMaxChars: null,
    ownership: "agentDelegatedToUser",
    userTookOver: false,
    tabUrls: [],
  }}));
  process.exit(0);
}}

const task = !existing
  ? (INPUT.profileId
      ? await taskSpace(INPUT.spaceName, {{ profileId: INPUT.profileId }})
      : await taskSpace(INPUT.spaceName))
  : await taskSpace(INPUT.targetSpaceId);

const managedPages = await task.pages();
let cachedTabs = null;
const readTabsOnce = async () => {{
  if (cachedTabs === null) {{
    cachedTabs = await task.tabs();
  }}
  return cachedTabs;
}};

let page = managedPages.find((p) => p.label === INPUT.preferredPageLabel) ?? managedPages[0];
if (!page) {{
  const tabs = await readTabsOnce();
  if (tabs.length > 0) {{
    page = await task.adopt(tabs[0].page);
  }} else {{
    page = await task.newPage();
  }}
}}

const stepLogs = [];
if (INPUT.probeStateFirst) {{
  try {{
    const preInfo = await page.info();
    stepLogs.push(`recovery: pre_state_read url=${{String(preInfo?.url ?? "")}} title=${{String(preInfo?.title ?? "")}}`);
  }} catch (probeErr) {{
    stepLogs.push(`recovery: pre_state_read_failed (${{probeErr?.message ?? String(probeErr)}})`);
  }}
}}

let snapshotText = "";
let explicitSnapshot = false;
let explicitScreenshot = false;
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
      await page.fill(action.selector, action.value, {{ timeout: INPUT.timeoutMs }});
      stepLogs.push(`fill: ${{action.selector}}`);
      break;
    case "click":
      await page.click(action.selector, {{ timeout: INPUT.timeoutMs }});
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
    case "screenshot":
      explicitScreenshot = true;
      stepLogs.push("screenshot: requested");
      break;
    default:
      throw new Error(`Unsupported browser action: ${{action.type}}`);
  }}
}}

if (!explicitSnapshot) {{
  snapshotText = String(await page.snapshot());
  stepLogs.push("snapshot: auto");
}}

const info = await page.info();
const url = String(info?.url ?? "");
const title = String(info?.title ?? "");
const tabUrls = [];
try {{
  const currentTabs = await readTabsOnce();
  for (const t of currentTabs) {{
    if (t && typeof t.url === "string" && t.url.trim()) {{
      tabUrls.push(t.url.trim());
    }}
  }}
}} catch (_) {{}}
if (url && !tabUrls.includes(url)) {{
  tabUrls.push(url);
}}

let screenshotBase64 = null;
if (INPUT.captureScreenshot || explicitScreenshot) {{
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
  ownership: "agent",
  userTookOver: false,
  tabUrls,
}}));
"#
    ))
}

/// Hands control of an agent-owned TaskSpace to the user for login / CAPTCHA / 2FA (Section 6.7 / R-09).
pub(crate) fn build_hand_off_script(ego_space_id: i64) -> String {
    format!(
        r#"const existing = (await listTaskSpaces()).find((s) => s.id === {ego_space_id});
if (!existing) {{
  throw new Error("TaskSpace {ego_space_id} not found for handOff");
}}
const task = await taskSpace({ego_space_id});
let currentUrl = "";
try {{
  const pages = await task.pages();
  if (pages.length > 0) {{
    const info = await pages[0].info();
    currentUrl = String(info?.url ?? "");
  }}
}} catch (_) {{}}
await task.handOff();
console.log("{RESULT_SENTINEL}" + JSON.stringify({{
  taskSpaceId: {ego_space_id},
  url: currentUrl,
  ownership: "agentDelegatedToUser",
}}));
"#
    )
}

/// Reclaims a delegated TaskSpace back from the user on the next turn (Section 6.7 / R-09).
pub(crate) fn build_take_over_script(ego_space_id: i64) -> String {
    format!(
        r#"const existing = (await listTaskSpaces()).find((s) => s.id === {ego_space_id});
if (!existing) {{
  throw new Error("TaskSpace {ego_space_id} not found for takeOver");
}}
const task = existing.ownership === "agentDelegatedToUser"
  ? await takeOverTaskSpace({ego_space_id})
  : await taskSpace({ego_space_id});
let currentUrl = "";
let currentTitle = "";
try {{
  const pages = await task.pages();
  if (pages.length > 0) {{
    const info = await pages[0].info();
    currentUrl = String(info?.url ?? "");
    currentTitle = String(info?.title ?? "");
  }}
}} catch (_) {{}}
console.log("{RESULT_SENTINEL}" + JSON.stringify({{
  taskSpaceId: {ego_space_id},
  url: currentUrl,
  title: currentTitle,
  ownership: "agent",
}}));
"#
    )
}

/// Queries available browser profiles via `profiles()` (Section 6.7).
pub(crate) fn build_list_profiles_script() -> String {
    format!(
        r#"let list = [];
if (typeof profiles === "function") {{
  const raw = await profiles();
  if (Array.isArray(raw)) {{
    list = raw.map((p, idx) => ({{
      id: String(p.id ?? p.profileId ?? p.name ?? `profile-${{idx}}`),
      name: String(p.name ?? p.label ?? p.id ?? `Profile ${{idx + 1}}`),
      isDefault: Boolean(p.isDefault ?? p.default ?? idx === 0),
    }}));
  }}
}}
console.log("{RESULT_SENTINEL}" + JSON.stringify({{ profiles: list }}));
"#
    )
}

pub(crate) fn build_finish_script(ego_space_id: i64) -> String {
    format!(
        r#"const existing = (await listTaskSpaces()).find((s) => s.id === {ego_space_id});
if (existing) {{
  const task = existing.ownership === "agentDelegatedToUser"
    ? await takeOverTaskSpace({ego_space_id})
    : existing.ownership === "user"
      ? await claimTaskSpace({ego_space_id})
      : await taskSpace({ego_space_id});
  await task.finish({{ keep: [] }});
}}
"#
    )
}

fn sentinel_payload(stream: &str) -> Option<&str> {
    stream
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix(RESULT_SENTINEL))
}

/// Ego lite versions can print the framed script result on stdout or stderr.
pub(super) fn result_stream(stdout: String, stderr: String) -> String {
    if sentinel_payload(&stdout).is_some() {
        stdout
    } else if sentinel_payload(&stderr).is_some() {
        stderr
    } else {
        format!("{stdout}\n{stderr}")
    }
}

pub(crate) fn parse_sentinel_json<T: serde::de::DeserializeOwned>(
    stream: &str,
) -> Result<T, AppError> {
    let payload = sentinel_payload(stream).ok_or_else(|| {
        runtime_setup_error(stream).unwrap_or_else(|| {
            AppError::Browser("ego-browser output missing result sentinel".into())
        })
    })?;

    serde_json::from_str::<T>(payload)
        .map_err(|err| AppError::Browser(format!("Failed to parse ego-browser JSON output: {err}")))
}

pub(crate) fn parse_ego_script_output(stream: &str) -> Result<EgoScriptOutput, AppError> {
    parse_sentinel_json(stream)
}

pub(crate) fn last_requested_snapshot_limit(actions: &[BrowserAction]) -> Option<usize> {
    actions.iter().rev().find_map(|action| match action {
        BrowserAction::Snapshot { max_chars } => *action_limit_opt(max_chars),
        _ => None,
    })
}

fn action_limit_opt(max_chars: &Option<usize>) -> &Option<usize> {
    max_chars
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
    let compact = snapshot.split_whitespace().collect::<Vec<_>>().join(" ");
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

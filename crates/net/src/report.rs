//! Section 7.3 two-tier remote telemetry & preview (`crates/net/src/report.rs`).
//!
//! - Default is `TelemetryMode::Off` (zero network traffic).
//! - Endpoint URL is user-configurable (Plan Section 9 #2).
//! - Tier 1 (`Stats`): compile-time allowlist of event names and strictly numeric / enum /
//!   error-code fields ONLY. Message content, secrets, URLs, hostnames, and tool arguments
//!   can NEVER appear in `Stats` payloads.
//! - Tier 2 (`FullLogs`): sanitized log lines (redacting API keys, Bearer tokens, and secret
//!   fields) with explicit user warning that URLs, hostnames, and tool parameters may appear.
//! - Upload uses plain `reqwest` HTTP POST (no external telemetry SDK); upload failures are
//!   logged and NEVER block or fail main application flows.

use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use kernel::{AppResult, RunTraceEvent, TelemetryConfig, TelemetryMode, TelemetryPreview};

pub const TELEMETRY_APP_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Per-process authentication header for local telemetry/feedback ingest endpoints.
pub const REPORTER_TOKEN_HEADER: &str = "x-noexp-reporter-token";
const TELEMETRY_UPLOAD_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_PREVIEW_LOG_LINES: usize = 100;

static PROCESS_REPORTER_TOKEN: OnceLock<String> = OnceLock::new();

/// Returns the per-process random 64-hex-char token attached to telemetry and feedback
/// ingest requests (`X-Noexp-Reporter-Token`), replacing static header exemptions.
pub fn process_reporter_token() -> &'static str {
    PROCESS_REPORTER_TOKEN
        .get_or_init(|| format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple()))
        .as_str()
}

pub const FULL_LOGS_WARNING: &str =
    "Full logs mode includes sanitized diagnostic logs that may contain URLs, hostnames, and tool parameters. Chat message bodies and API keys are never included.";

/// Compile-time allowlist of trace event names permitted in Tier 1 (`Stats`) telemetry.
pub const STATS_EVENT_ALLOWLIST: &[&str] = &[
    "run_start",
    "run_completed",
    "run_cancelled",
    "run_failed",
    "attempt_done",
    "attempt_retry",
    "attempt_failed",
    "feedback_submitted",
    "turn_retry",
    "tool_done",
    "tool_error",
    "context_compacted",
    "compaction_failed_continuing",
    "approval_requested",
    "approval_rejected",
    "capability_requested",
    "browser_handed_off",
    "browser_take_over",
    "concurrency_throttled",
    "delegate_completed",
    "delegate_verified",
    "delegate_rework",
    "sub_run_start",
    "sub_run_done",
    "sub_run_cancelled",
    "sub_run_loop_limit",
    "guard_rule_saved",
    "guard_rule_deleted",
    "guard_exception_saved",
    "guard_exception_deleted",
    "guard_rules_reset",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatsPhase {
    Idle,
    CompilingPrompt,
    Streaming,
    ExecutingTool,
    AwaitingApproval,
    SelfHealing,
    Completed,
    Cancelled,
    Failed,
    Unknown,
}

impl StatsPhase {
    fn from_trace_phase(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "idle" => Self::Idle,
            "compiling_prompt" => Self::CompilingPrompt,
            "streaming" => Self::Streaming,
            "executing_tool" => Self::ExecutingTool,
            "awaiting_approval" => Self::AwaitingApproval,
            "self_healing" => Self::SelfHealing,
            "completed" => Self::Completed,
            "cancelled" => Self::Cancelled,
            "failed" => Self::Failed,
            _ => Self::Unknown,
        }
    }
}

/// Strictly typed Tier 1 (`Stats`) record: ONLY allowlisted event name, enum phase,
/// numeric counters/durations/tokens, validated error code, repo-relative source location,
/// validated module path, and app version. Message content, secrets, URLs, hostnames, and
/// user filesystem paths can NEVER appear here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsTelemetryRecord {
    pub event: String,
    pub phase: StatsPhase,
    pub turn: u32,
    pub attempt: u32,
    pub step: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module_path: Option<String>,
    pub app_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsErrorHotspotSummary {
    pub error_code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module_path: Option<String>,
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryEnvelope<T> {
    pub schema: &'static str,
    pub mode: TelemetryMode,
    pub app_version: &'static str,
    pub record_count: u32,
    pub records: Vec<T>,
}

pub fn match_allowlisted_event(raw: &str) -> Option<&'static str> {
    STATS_EVENT_ALLOWLIST
        .iter()
        .copied()
        .find(|allowed| *allowed == raw)
}

pub fn validate_telemetry_error_code(raw: Option<&str>) -> Option<String> {
    let code = raw?.trim();
    let (prefix, digits) = code.split_once('-')?;
    let prefix_ok =
        prefix.len() == 3 && prefix.bytes().all(|b| b.is_ascii_uppercase());
    let digits_ok =
        (3..=4).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    if prefix_ok && digits_ok {
        Some(code.to_string())
    } else {
        None
    }
}

/// Strictly validates a repo-relative source file path for Tier 1 (`Stats`) telemetry.
/// Accepts ONLY normalized `crates/.../*.rs` or `src/.../*.ts(x)` paths without traversal,
/// URLs, hostnames, or local user home directory prefixes.
pub fn validate_telemetry_source_file(raw: &str) -> Option<String> {
    let normalized = kernel::normalize_source_file(raw);
    let trimmed = normalized.trim();
    if trimmed.is_empty()
        || trimmed.len() > 160
        || trimmed.contains("..")
        || trimmed.contains("://")
        || trimmed.starts_with('/')
        || trimmed.contains(':')
    {
        return None;
    }
    let allowed_prefix = trimmed.starts_with("crates/") || trimmed.starts_with("src/");
    let allowed_ext = trimmed.ends_with(".rs")
        || trimmed.ends_with(".ts")
        || trimmed.ends_with(".tsx")
        || trimmed.ends_with(".mjs");
    let chars_ok = trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'.'));
    if allowed_prefix && allowed_ext && chars_ok {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// Strictly validates a Rust/TS module path (`core::run::streaming`, etc.) for Tier 1 (`Stats`).
pub fn validate_telemetry_module_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 96 || trimmed.contains("://") {
        return None;
    }
    let parts_ok = trimmed
        .split("::")
        .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'));
    if parts_ok {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn extract_numeric_field(summary: &str, key_eq: &str) -> Option<u64> {
    for token in summary.split_whitespace() {
        if let Some(raw_num) = token.strip_prefix(key_eq) {
            let digits: String = raw_num
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(val) = digits.parse::<u64>() {
                return Some(val);
            }
        }
    }
    None
}

fn extract_source_location(summary: &str) -> (Option<String>, Option<u32>, Option<String>) {
    let mut source_file: Option<String> = None;
    let mut source_line: Option<u32> = None;
    let mut module_path: Option<String> = None;

    // 1. Detect bracketed `[crates/.../file.rs:142]` or `[crates/.../file.rs]` suffixes
    //    written by `RunTraceRecorder::record_error` / `streaming.rs`.
    let mut rest = summary;
    while let Some(open) = rest.find('[') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(']') else {
            break;
        };
        let inside = after_open[..close].trim();
        if let Some((path_part, line_part)) = inside.rsplit_once(':') {
            if let Ok(line_num) = line_part.parse::<u32>() {
                if let Some(valid_path) = validate_telemetry_source_file(path_part) {
                    source_file = Some(valid_path);
                    source_line = Some(line_num);
                }
            }
        } else if let Some(valid_path) = validate_telemetry_source_file(inside) {
            source_file = Some(valid_path);
        }
        rest = &after_open[close + 1..];
    }

    // 2. Also detect `src=<path>:<line>`, `source_file=<path>`, `source_line=<n>`, `module_path=<mod>`.
    for token in summary.split_whitespace() {
        let clean = token.trim_matches(|c| matches!(c, ',' | ';' | ')' | '(' | '"' | '\'' | '[' | ']'));
        if let Some(raw) = clean
            .strip_prefix("src=")
            .or_else(|| clean.strip_prefix("source_file="))
        {
            if let Some((path_part, line_part)) = raw.rsplit_once(':') {
                if let Ok(line_num) = line_part.parse::<u32>() {
                    if let Some(valid_path) = validate_telemetry_source_file(path_part) {
                        source_file = Some(valid_path);
                        source_line = Some(line_num);
                    }
                    continue;
                }
            }
            if let Some(valid_path) = validate_telemetry_source_file(raw) {
                source_file = Some(valid_path);
            }
        } else if let Some(raw_line) = clean.strip_prefix("source_line=") {
            if let Ok(line_num) = raw_line.parse::<u32>() {
                source_line = Some(line_num);
            }
        } else if let Some(raw_mod) = clean.strip_prefix("module_path=") {
            if let Some(valid_mod) = validate_telemetry_module_path(raw_mod) {
                module_path = Some(valid_mod);
            }
        }
    }

    (source_file, source_line, module_path)
}

type HotspotKey = (String, Option<String>, Option<u32>, Option<String>);

/// Aggregates error code + source location hotspots from Tier 1 `StatsTelemetryRecord`s.
pub fn aggregate_stats_error_hotspots(
    records: &[StatsTelemetryRecord],
) -> Vec<StatsErrorHotspotSummary> {
    let mut counts: std::collections::HashMap<HotspotKey, u32> = std::collections::HashMap::new();
    for rec in records {
        let Some(code) = rec.error_code.as_ref() else {
            continue;
        };
        let key = (
            code.clone(),
            rec.source_file.clone(),
            rec.source_line,
            rec.module_path.clone(),
        );
        *counts.entry(key).or_insert(0) += 1;
    }
    let mut out: Vec<StatsErrorHotspotSummary> = counts
        .into_iter()
        .map(
            |((error_code, source_file, source_line, module_path), count)| {
                StatsErrorHotspotSummary {
                    error_code,
                    source_file,
                    source_line,
                    module_path,
                    count,
                }
            },
        )
        .collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then(a.error_code.cmp(&b.error_code)));
    out
}

/// Projects raw `run_trace` events into strictly allowlisted Tier 1 `StatsTelemetryRecord`s.
pub fn build_stats_records(traces: &[RunTraceEvent]) -> Vec<StatsTelemetryRecord> {
    traces
        .iter()
        .filter_map(|ev| {
            let allowed = match_allowlisted_event(&ev.event)?;
            let (source_file, source_line, module_path) = extract_source_location(&ev.summary);
            let tokens = extract_numeric_field(&ev.summary, "tokens=")
                .and_then(|v| u32::try_from(v).ok());
            Some(StatsTelemetryRecord {
                event: allowed.to_string(),
                phase: StatsPhase::from_trace_phase(&ev.phase),
                turn: ev.turn,
                attempt: ev.attempt,
                step: ev.step,
                duration_ms: extract_numeric_field(&ev.summary, "duration_ms="),
                tokens,
                error_code: validate_telemetry_error_code(ev.error_code.as_deref()),
                source_file,
                source_line,
                module_path,
                app_version: TELEMETRY_APP_VERSION.to_string(),
            })
        })
        .collect()
}

fn redact_prefixed_token(input: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(prefix) {
        out.push_str(&rest[..pos]);
        out.push_str("[REDACTED]");
        let after = &rest[pos + prefix.len()..];
        let token_len = after
            .bytes()
            .take_while(|b| {
                b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'=')
            })
            .count();
        rest = &after[token_len..];
    }
    out.push_str(rest);
    out
}

fn redact_kv_secret(input: &str, key_marker: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let lower = input.to_ascii_lowercase();
    let marker_lower = key_marker.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(rel_pos) = lower[cursor..].find(&marker_lower) {
        let abs_pos = cursor + rel_pos;
        let val_start = abs_pos + key_marker.len();
        out.push_str(&input[cursor..val_start]);
        let after = &input[val_start..];
        let trimmed_ws_len = after.bytes().take_while(|b| *b == b' ' || *b == b'"' || *b == b'\'').count();
        out.push_str(&after[..trimmed_ws_len]);
        let val_body = &after[trimmed_ws_len..];
        let secret_len = val_body
            .bytes()
            .take_while(|b| !b.is_ascii_whitespace() && !matches!(b, b'"' | b'\'' | b',' | b'}' | b';'))
            .count();
        out.push_str("[REDACTED]");
        cursor = val_start + trimmed_ws_len + secret_len;
    }
    out.push_str(&input[cursor..]);
    out
}

/// Redacts API keys, Bearer tokens, and secret key-value assignments from a diagnostic log line.
pub fn sanitize_log_line(raw: &str) -> String {
    let mut s = raw.to_string();
    for prefix in ["sk-ant-", "sk-proj-", "sk-", "Bearer ", "bearer "] {
        s = redact_prefixed_token(&s, prefix);
    }
    for marker in [
        "api_key=",
        "apiKey=",
        "api_key:",
        "apiKey:",
        "\"api_key\":",
        "\"apiKey\":",
        "x-api-key:",
        "x-api-key=",
        "authorization:",
        "password=",
        "\"password\":",
        "password:",
        "token=",
        "\"token\":",
        "token:",
        "secret=",
        "\"secret\":",
        "secret:",
    ] {
        s = redact_kv_secret(&s, marker);
    }
    s
}

/// Builds a transparent, user-inspectable `TelemetryPreview` for Settings UI.
pub fn build_telemetry_preview(
    config: &TelemetryConfig,
    traces: &[RunTraceEvent],
    log_lines: &[String],
    override_mode: Option<TelemetryMode>,
) -> AppResult<TelemetryPreview> {
    let mode = override_mode.unwrap_or(config.mode);
    match mode {
        TelemetryMode::Off => Ok(TelemetryPreview {
            mode,
            endpoint: config.endpoint.clone(),
            record_count: 0,
            payload_json: "[]".to_string(),
            warning: None,
        }),
        TelemetryMode::Stats => {
            let records = build_stats_records(traces);
            let count = records.len() as u32;
            let envelope = TelemetryEnvelope {
                schema: "noexp.telemetry.stats.v1",
                mode,
                app_version: TELEMETRY_APP_VERSION,
                record_count: count,
                records,
            };
            Ok(TelemetryPreview {
                mode,
                endpoint: config.endpoint.clone(),
                record_count: count,
                payload_json: serde_json::to_string_pretty(&envelope)?,
                warning: None,
            })
        }
        TelemetryMode::FullLogs => {
            let sanitized: Vec<String> = log_lines
                .iter()
                .rev()
                .take(MAX_PREVIEW_LOG_LINES)
                .rev()
                .map(|line| sanitize_log_line(line))
                .collect();
            let count = sanitized.len() as u32;
            let envelope = TelemetryEnvelope {
                schema: "noexp.telemetry.full_logs.v1",
                mode,
                app_version: TELEMETRY_APP_VERSION,
                record_count: count,
                records: sanitized,
            };
            Ok(TelemetryPreview {
                mode,
                endpoint: config.endpoint.clone(),
                record_count: count,
                payload_json: serde_json::to_string_pretty(&envelope)?,
                warning: Some(FULL_LOGS_WARNING.to_string()),
            })
        }
    }
}

fn split_endpoint_fragment_token(endpoint: &str) -> (&str, Option<&str>) {
    let Some((base, frag)) = endpoint.split_once('#') else {
        return (endpoint, None);
    };
    for part in frag.split('&') {
        if let Some(tok) = part.strip_prefix("token=") {
            let trimmed = tok.trim();
            if !trimmed.is_empty() {
                return (base, Some(trimmed));
            }
        }
    }
    (base, None)
}

/// Flushes telemetry to the configured HTTP endpoint using plain `reqwest`.
/// Returns `true` on HTTP 2xx, `false` when disabled/unconfigured/failed.
/// Upload failures are ALWAYS logged and NEVER propagated as blocking errors (Section 7.3).
pub async fn flush_telemetry(
    config: &TelemetryConfig,
    traces: &[RunTraceEvent],
    log_lines: &[String],
) -> bool {
    if config.mode == TelemetryMode::Off {
        return false;
    }
    let endpoint = config.endpoint.trim();
    if endpoint.is_empty() {
        return false;
    }
    if !(endpoint.starts_with("http://") || endpoint.starts_with("https://")) {
        tracing::warn!(
            module = "NET",
            code = "NET-091",
            endpoint = %endpoint,
            "Telemetry endpoint must use http:// or https://; skipping upload"
        );
        return false;
    }

    let preview = match build_telemetry_preview(config, traces, log_lines, None) {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!(
                module = "NET",
                code = "NET-092",
                error = %err,
                "Failed to serialize telemetry payload; skipping upload"
            );
            return false;
        }
    };
    if preview.record_count == 0 {
        return false;
    }

    let client = match reqwest::Client::builder()
        .timeout(TELEMETRY_UPLOAD_TIMEOUT)
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!(
                module = "NET",
                code = "NET-093",
                error = %err,
                "Failed to build HTTP client for telemetry upload"
            );
            return false;
        }
    };

    let (post_url, bearer_token) = split_endpoint_fragment_token(endpoint);
    let mut req = client
        .post(post_url)
        .header("Content-Type", "application/json")
        .header(REPORTER_TOKEN_HEADER, process_reporter_token());
    if let Some(token) = bearer_token {
        req = req.header("Authorization", format!("Bearer {token}"));
    }

    match req.body(preview.payload_json).send().await {
        Ok(resp) if resp.status().is_success() => {
            tracing::info!(
                module = "NET",
                event = "telemetry_flushed",
                mode = ?config.mode,
                records = preview.record_count,
                "Uploaded remote telemetry batch"
            );
            true
        }
        Ok(resp) => {
            tracing::warn!(
                module = "NET",
                code = "NET-090",
                status = resp.status().as_u16(),
                "Remote telemetry upload rejected by endpoint; ignoring without blocking"
            );
            false
        }
        Err(err) => {
            tracing::warn!(
                module = "NET",
                code = "NET-090",
                error = %err,
                "Remote telemetry upload failed; ignoring without blocking"
            );
            false
        }
    }
}

/// Derives the `/api/feedback/ingest` endpoint from a configured telemetry endpoint URL.
pub fn derive_feedback_ingest_url(endpoint: &str) -> Option<(String, Option<String>)> {
    let trimmed = endpoint.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return None;
    }
    let (base, bearer) = split_endpoint_fragment_token(trimmed);
    let clean_base = base.trim_end_matches('/');
    let url = if clean_base.ends_with("/api/feedback/ingest") {
        clean_base.to_string()
    } else if let Some(prefix) = clean_base.strip_suffix("/api/telemetry/ingest") {
        format!("{prefix}/api/feedback/ingest")
    } else {
        format!("{clean_base}/api/feedback/ingest")
    };
    Some((url, bearer.map(ToString::to_string)))
}

/// Non-blocking forward of a sanitized `FeedbackReport` to the configured self-hosted endpoint.
/// Failures are logged and NEVER block local persistence.
pub async fn forward_feedback_report(
    config: &TelemetryConfig,
    report: &kernel::FeedbackReport,
) -> bool {
    if config.mode == TelemetryMode::Off {
        return false;
    }
    let Some((post_url, bearer_token)) = derive_feedback_ingest_url(&config.endpoint) else {
        return false;
    };
    let body = match serde_json::to_string(report) {
        Ok(b) => b,
        Err(err) => {
            tracing::warn!(code = "NET-094", error = %err, "Failed to serialize feedback for forwarding");
            return false;
        }
    };
    let client = match reqwest::Client::builder()
        .timeout(TELEMETRY_UPLOAD_TIMEOUT)
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!(code = "NET-094", error = %err, "Failed to build HTTP client for feedback forward");
            return false;
        }
    };
    let mut req = client
        .post(&post_url)
        .header("Content-Type", "application/json")
        .header(REPORTER_TOKEN_HEADER, process_reporter_token());
    if let Some(token) = bearer_token {
        req = req.header("Authorization", format!("Bearer {token}"));
    }
    match req.body(body).send().await {
        Ok(resp) if resp.status().is_success() => true,
        Ok(resp) => {
            tracing::warn!(
                code = "NET-094",
                status = resp.status().as_u16(),
                "Remote feedback ingest rejected; local copy preserved"
            );
            false
        }
        Err(err) => {
            tracing::warn!(
                code = "NET-094",
                error = %err,
                "Remote feedback ingest failed; local copy preserved"
            );
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    fn sample_traces() -> Vec<RunTraceEvent> {
        vec![
            RunTraceEvent {
                run_id: "run-1".to_string(),
                parent_run_id: None,
                conversation_id: "conv-1".to_string(),
                seq: 1,
                ts: "2026-12-01T00:00:00Z".to_string(),
                phase: "executing_tool".to_string(),
                turn: 1,
                attempt: 1,
                step: 2,
                role: Some("assistant".to_string()),
                event: "tool_done".to_string(),
                error_code: None,
                summary: "tool=ssh_exec host=secret-prod.internal url=https://private.corp duration_ms=145 api_key=sk-secret999"
                    .to_string(),
            },
            RunTraceEvent {
                run_id: "run-1".to_string(),
                parent_run_id: None,
                conversation_id: "conv-1".to_string(),
                seq: 2,
                ts: "2026-12-01T00:00:01Z".to_string(),
                phase: "failed".to_string(),
                turn: 1,
                attempt: 2,
                step: 2,
                role: Some("assistant".to_string()),
                event: "run_failed".to_string(),
                error_code: Some("NET-001".to_string()),
                summary: "USER_PRIVATE_MESSAGE_BODY_SHOULD_NEVER_LEAK".to_string(),
            },
            RunTraceEvent {
                run_id: "run-1".to_string(),
                parent_run_id: None,
                conversation_id: "conv-1".to_string(),
                seq: 3,
                ts: "2026-12-01T00:00:02Z".to_string(),
                phase: "streaming".to_string(),
                turn: 1,
                attempt: 1,
                step: 0,
                role: None,
                event: "non_allowlisted_debug_event".to_string(),
                error_code: Some("FREE_FORM_NOT_CODE".to_string()),
                summary: "sensitive".to_string(),
            },
        ]
    }

    #[tokio::test]
    async fn stage7_telemetry_default_off_stats_allowlist_full_logs_redaction_and_nonblocking_failure() {
        // 1. Default TelemetryConfig is Off and sends ZERO HTTP requests
        let default_cfg = TelemetryConfig::default();
        assert_eq!(default_cfg.mode, TelemetryMode::Off);
        assert!(
            !flush_telemetry(&default_cfg, &sample_traces(), &[]).await,
            "Off mode must never upload"
        );

        // 2. Stats mode uploads ONLY allowlisted events and strictly numeric/enum/error_code fields
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let received = Arc::new(Mutex::new(String::new()));
        let rec_c = Arc::clone(&received);

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.expect("accept");
            let mut buf = vec![0_u8; 8192];
            let n = sock.read(&mut buf).await.expect("read");
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            *rec_c.lock().expect("lock") = req;
            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            sock.write_all(resp.as_bytes()).await.expect("write");
        });

        let stats_cfg = TelemetryConfig {
            mode: TelemetryMode::Stats,
            endpoint: format!("http://{addr}/ingest"),
            updated_at: String::new(),
        };
        let ok = flush_telemetry(&stats_cfg, &sample_traces(), &[]).await;
        assert!(ok, "Stats upload to local test receiver should succeed");
        server.await.expect("server join");

        let body = received.lock().expect("lock").clone();
        let lower_req = body.to_ascii_lowercase();
        let expected_tok = process_reporter_token();
        assert_eq!(expected_tok.len(), 64);
        assert!(expected_tok.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(
            lower_req.contains(&format!("{REPORTER_TOKEN_HEADER}: {expected_tok}")),
            "telemetry upload must attach per-process random {REPORTER_TOKEN_HEADER}"
        );
        assert!(
            !lower_req.contains("x-noexp-reporter: rust-v1"),
            "static x-noexp-reporter header must be removed"
        );
        assert!(body.contains("\"schema\":\"noexp.telemetry.stats.v1\"") || body.contains("noexp.telemetry.stats.v1"));
        assert!(body.contains("tool_done"));
        assert!(body.contains("run_failed"));
        assert!(body.contains("NET-001"));
        assert!(body.contains("145"));
        // MUST NOT contain non-allowlisted events, message content, URLs, hostnames, or keys!
        assert!(!body.contains("non_allowlisted_debug_event"));
        assert!(!body.contains("USER_PRIVATE_MESSAGE_BODY"));
        assert!(!body.contains("secret-prod.internal"));
        assert!(!body.contains("https://private.corp"));
        assert!(!body.contains("sk-secret999"));

        // 3. FullLogs preview redacts API keys / Bearer tokens and attaches explicit warning
        let logs = vec![
            "2026-12-01 INFO module=NET url=https://gateway.example Authorization: Bearer sk-live-secret123".to_string(),
            "2026-12-01 WARN module=MEM api_key=qdrant-key-999 host=qdrant.internal".to_string(),
        ];
        let preview = build_telemetry_preview(
            &stats_cfg,
            &sample_traces(),
            &logs,
            Some(TelemetryMode::FullLogs),
        )
        .expect("full logs preview");
        assert!(preview.warning.is_some());
        assert_eq!(preview.record_count, 2);
        assert!(!preview.payload_json.contains("sk-live-secret123"));
        assert!(!preview.payload_json.contains("qdrant-key-999"));
        assert!(preview.payload_json.contains("[REDACTED]"));

        // 4. Failing / 500 endpoint returns false gracefully without blocking or panicking
        let err_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind err");
        let err_addr = err_listener.local_addr().expect("err addr");
        let err_server = tokio::spawn(async move {
            let (mut sock, _) = err_listener.accept().await.expect("accept err");
            let mut buf = vec![0_u8; 4096];
            let _n = sock.read(&mut buf).await;
            let resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 3\r\nConnection: close\r\n\r\nerr";
            let _w = sock.write_all(resp.as_bytes()).await;
        });
        let fail_cfg = TelemetryConfig {
            mode: TelemetryMode::Stats,
            endpoint: format!("http://{err_addr}/fail"),
            updated_at: String::new(),
        };
        assert!(!flush_telemetry(&fail_cfg, &sample_traces(), &[]).await);
        err_server.await.expect("err server join");
    }

    #[test]
    fn stats_telemetry_extracts_repo_source_locations_and_rejects_user_paths_and_urls() {
        let traces = vec![
            RunTraceEvent {
                run_id: "r1".to_string(),
                parent_run_id: None,
                conversation_id: "c1".to_string(),
                seq: 1,
                ts: "2026-12-01T00:00:00Z".to_string(),
                phase: "failed".to_string(),
                turn: 1,
                attempt: 1,
                step: 1,
                role: None,
                event: "run_failed".to_string(),
                error_code: Some("NET-001".to_string()),
                summary: "src=crates/core/src/run/streaming.rs:142 module_path=core::run::streaming tokens=512 duration_ms=230".to_string(),
            },
            RunTraceEvent {
                run_id: "r2".to_string(),
                parent_run_id: None,
                conversation_id: "c1".to_string(),
                seq: 2,
                ts: "2026-12-01T00:00:01Z".to_string(),
                phase: "failed".to_string(),
                turn: 1,
                attempt: 1,
                step: 1,
                role: None,
                event: "run_failed".to_string(),
                error_code: Some("NET-001".to_string()),
                summary: "src=https://evil.internal/secret.rs:10 module_path=http://bad.host".to_string(),
            },
        ];

        let stats = build_stats_records(&traces);
        assert_eq!(stats.len(), 2);
        assert_eq!(
            stats[0].source_file.as_deref(),
            Some("crates/core/src/run/streaming.rs")
        );
        assert_eq!(stats[0].source_line, Some(142));
        assert_eq!(stats[0].module_path.as_deref(), Some("core::run::streaming"));
        assert_eq!(stats[0].tokens, Some(512));

        // Non-repo URLs / user absolute paths MUST be stripped in Stats mode!
        assert_eq!(stats[1].source_file, None);
        assert_eq!(stats[1].module_path, None);
        assert_eq!(
            validate_telemetry_source_file("/Users/alice/private/secret.rs"),
            None
        );

        let hotspots = aggregate_stats_error_hotspots(&stats);
        assert_eq!(hotspots.len(), 2);
        assert!(hotspots.iter().any(|h| h.error_code == "NET-001"
            && h.source_file.as_deref() == Some("crates/core/src/run/streaming.rs")
            && h.source_line == Some(142)));

        // Cross-track RunTraceRecorder bracketed `[path:line]` format + event names.
        let bracket_traces = vec![
            RunTraceEvent {
                run_id: "r3".to_string(),
                parent_run_id: None,
                conversation_id: "c1".to_string(),
                seq: 3,
                ts: "2026-12-01T00:00:02Z".to_string(),
                phase: "failed".to_string(),
                turn: 1,
                attempt: 1,
                step: 1,
                role: None,
                event: "attempt_failed".to_string(),
                error_code: Some("NET-002".to_string()),
                summary: "SSE connection dropped [crates/net/src/sse.rs:142]".to_string(),
            },
            RunTraceEvent {
                run_id: "r3".to_string(),
                parent_run_id: None,
                conversation_id: "c1".to_string(),
                seq: 4,
                ts: "2026-12-01T00:00:03Z".to_string(),
                phase: "completed".to_string(),
                turn: 1,
                attempt: 2,
                step: 1,
                role: None,
                event: "attempt_done".to_string(),
                error_code: None,
                summary: "completed duration_ms=90 tokens=128".to_string(),
            },
        ];
        let bracket_stats = build_stats_records(&bracket_traces);
        assert_eq!(bracket_stats.len(), 2);
        assert_eq!(bracket_stats[0].event, "attempt_failed");
        assert_eq!(
            bracket_stats[0].source_file.as_deref(),
            Some("crates/net/src/sse.rs")
        );
        assert_eq!(bracket_stats[0].source_line, Some(142));
        assert_eq!(bracket_stats[1].event, "attempt_done");
        assert_eq!(
            split_endpoint_fragment_token("http://127.0.0.1:1421/api/telemetry/ingest#token=noexp-abc"),
            ("http://127.0.0.1:1421/api/telemetry/ingest", Some("noexp-abc"))
        );
    }
}

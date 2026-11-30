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

use std::time::Duration;

use serde::{Deserialize, Serialize};

use kernel::{AppResult, RunTraceEvent, TelemetryConfig, TelemetryMode, TelemetryPreview};

pub const TELEMETRY_APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const TELEMETRY_UPLOAD_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_PREVIEW_LOG_LINES: usize = 100;

pub const FULL_LOGS_WARNING: &str =
    "Full logs mode includes sanitized diagnostic logs that may contain URLs, hostnames, and tool parameters. Chat message bodies and API keys are never included.";

/// Compile-time allowlist of trace event names permitted in Tier 1 (`Stats`) telemetry.
pub const STATS_EVENT_ALLOWLIST: &[&str] = &[
    "run_start",
    "run_completed",
    "run_cancelled",
    "run_failed",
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
/// numeric counters/durations, validated error code, and app version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsTelemetryRecord {
    pub event: String,
    pub phase: StatsPhase,
    pub turn: u32,
    pub attempt: u32,
    pub step: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    pub app_version: String,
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

fn match_allowlisted_event(raw: &str) -> Option<&'static str> {
    STATS_EVENT_ALLOWLIST
        .iter()
        .copied()
        .find(|allowed| *allowed == raw)
}

fn validate_error_code(raw: Option<&str>) -> Option<String> {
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

fn extract_numeric_duration_ms(summary: &str) -> Option<u64> {
    for token in summary.split_whitespace() {
        if let Some(raw_num) = token.strip_prefix("duration_ms=") {
            let digits: String = raw_num
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(ms) = digits.parse::<u64>() {
                return Some(ms);
            }
        }
    }
    None
}

/// Projects raw `run_trace` events into strictly allowlisted Tier 1 `StatsTelemetryRecord`s.
pub fn build_stats_records(traces: &[RunTraceEvent]) -> Vec<StatsTelemetryRecord> {
    traces
        .iter()
        .filter_map(|ev| {
            let allowed = match_allowlisted_event(&ev.event)?;
            Some(StatsTelemetryRecord {
                event: allowed.to_string(),
                phase: StatsPhase::from_trace_phase(&ev.phase),
                turn: ev.turn,
                attempt: ev.attempt,
                step: ev.step,
                duration_ms: extract_numeric_duration_ms(&ev.summary),
                error_code: validate_error_code(ev.error_code.as_deref()),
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

    match client
        .post(endpoint)
        .header("Content-Type", "application/json")
        .body(preview.payload_json)
        .send()
        .await
    {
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
}

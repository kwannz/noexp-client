//! Self-hosted telemetry ingest, feedback ingest, and monitor summary HTTP endpoints
//! (`crates/server/src/routes_monitor.rs`).
//!
//! All endpoints sit behind `host_and_origin_guard` and require valid `HttpOnly` session
//! cookie + `X-Noexp-Csrf` header, keeping the standalone Web shell 100% locked to local loopback.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use kernel::{FeedbackReport, FeedbackStatus};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::routes::{app_error_response, ServerState};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorSummaryQuery {
    #[serde(default)]
    pub window_hours: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TelemetryIngestItem {
    event: String,
    #[serde(default)]
    error_code: Option<String>,
    #[serde(default)]
    source_file: Option<String>,
    #[serde(default)]
    source_line: Option<u32>,
    #[serde(default)]
    module_path: Option<String>,
    #[serde(default)]
    duration_ms: Option<u64>,
    #[serde(default)]
    tokens: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum TelemetryIngestBody {
    Batch { records: Vec<TelemetryIngestItem> },
    Single(TelemetryIngestItem),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackIngestPayload {
    #[serde(default)]
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub error_code: Option<String>,
    #[serde(default)]
    pub source_file: Option<String>,
    #[serde(default)]
    pub source_line: Option<u32>,
    #[serde(default)]
    pub module_path: Option<String>,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub conversation_id: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub app_version: Option<String>,
    #[serde(default)]
    pub diagnostics_json: Option<String>,
}

fn sanitize_source_file(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed.len() > 200 || trimmed.contains("://") || trimmed.contains("..") {
        return None;
    }
    Some(kernel::normalize_source_file(trimmed))
}

fn sanitize_error_code(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed.len() > 24 {
        return None;
    }
    Some(trimmed.to_string())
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
        let trimmed_ws_len = after
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'"' || *b == b'\'')
            .count();
        out.push_str(&after[..trimmed_ws_len]);
        let val_body = &after[trimmed_ws_len..];
        let secret_len = val_body
            .bytes()
            .take_while(|b| {
                !b.is_ascii_whitespace() && !matches!(b, b'"' | b'\'' | b',' | b'}' | b';')
            })
            .count();
        out.push_str("[REDACTED]");
        cursor = val_start + trimmed_ws_len + secret_len;
    }
    out.push_str(&input[cursor..]);
    out
}

/// Strips API keys, Bearer tokens, and secret key-value fields before persisting ingested feedback.
fn redact_sensitive_text(raw: &str) -> String {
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

/// `POST /api/telemetry/ingest` — persists allowlisted usage/error metrics into local `telemetry_events`.
pub async fn telemetry_ingest_handler(
    State(state): State<ServerState>,
    headers: HeaderMap,
    payload: Result<Json<Value>, JsonRejection>,
) -> Response {
    if let Err(auth_err) = state.auth.verify_ingest_request(&headers) {
        return auth_err.into_response();
    }

    let Json(raw_value) = match payload {
        Ok(v) => v,
        Err(rejection) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "code": "invalid_input",
                    "message": format!("Invalid telemetry ingest JSON: {}", rejection.body_text())
                })),
            )
                .into_response();
        }
    };

    let parsed: TelemetryIngestBody = match serde_json::from_value(raw_value) {
        Ok(body) => body,
        Err(err) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "code": "invalid_input",
                    "message": format!("Unsupported telemetry ingest payload: {err}")
                })),
            )
                .into_response();
        }
    };

    let items = match parsed {
        TelemetryIngestBody::Batch { records } => records,
        TelemetryIngestBody::Single(item) => vec![item],
    };

    let mut accepted: u32 = 0;
    for item in items {
        let event = item.event.trim();
        if event.is_empty() || event.len() > 64 {
            continue;
        }
        let error_code = sanitize_error_code(item.error_code.as_deref());
        let source_file = sanitize_source_file(item.source_file.as_deref());
        let module_path = item
            .module_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 128 && !s.contains("://"));
        let duration_ms = item
            .duration_ms
            .and_then(|d| u32::try_from(d).ok())
            .unwrap_or(0);
        let tokens = item.tokens.unwrap_or(0);

        if let Err(err) = state.ctx.store.record_telemetry_metric(
            event,
            error_code.as_deref(),
            source_file.as_deref(),
            item.source_line,
            module_path,
            duration_ms,
            tokens,
        ) {
            return app_error_response(err);
        }
        accepted = accepted.saturating_add(1);
    }

    (StatusCode::OK, Json(json!({ "accepted": accepted }))).into_response()
}

/// `POST /api/feedback/ingest` — persists a sanitized feedback report into local `feedback_reports`.
pub async fn feedback_ingest_handler(
    State(state): State<ServerState>,
    headers: HeaderMap,
    payload: Result<Json<FeedbackIngestPayload>, JsonRejection>,
) -> Response {
    if let Err(auth_err) = state.auth.verify_ingest_request(&headers) {
        return auth_err.into_response();
    }

    let Json(input) = match payload {
        Ok(v) => v,
        Err(rejection) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "code": "invalid_input",
                    "message": format!("Invalid feedback ingest payload: {}", rejection.body_text())
                })),
            )
                .into_response();
        }
    };

    let title = redact_sensitive_text(input.title.trim());
    if title.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "code": "invalid_input",
                "message": "Feedback report requires a non-empty title"
            })),
        )
            .into_response();
    }

    let description = redact_sensitive_text(input.description.trim());
    let diagnostics_json = input
        .diagnostics_json
        .filter(|s| !s.trim().is_empty())
        .map(|raw| redact_sensitive_text(&raw))
        .unwrap_or_else(|| "{}".to_string());

    let report = FeedbackReport {
        id: input.id,
        title,
        description,
        error_code: sanitize_error_code(input.error_code.as_deref()),
        source_file: sanitize_source_file(input.source_file.as_deref()),
        source_line: input.source_line,
        module_path: input
            .module_path
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty()),
        run_id: input.run_id.filter(|s| !s.trim().is_empty()),
        conversation_id: input.conversation_id.filter(|s| !s.trim().is_empty()),
        tags: input.tags,
        status: FeedbackStatus::Open,
        platform: input
            .platform
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| std::env::consts::OS.to_string()),
        app_version: input
            .app_version
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string()),
        diagnostics_json,
        created_at: String::new(),
        updated_at: String::new(),
    };

    match state.ctx.store.save_feedback(&report) {
        Ok(saved) => (StatusCode::OK, Json(saved)).into_response(),
        Err(err) => app_error_response(err),
    }
}

/// `GET /api/monitor/summary?windowHours=24` — returns real-time `MonitorDashboardSnapshot`.
pub async fn monitor_summary_handler(
    State(state): State<ServerState>,
    headers: HeaderMap,
    Query(query): Query<MonitorSummaryQuery>,
) -> Response {
    if let Err(auth_err) = state.auth.verify_monitor_read(&headers) {
        return auth_err.into_response();
    }

    let window_hours = query.window_hours.unwrap_or(24).clamp(1, 720);
    match state.ctx.store.query_monitor_dashboard(window_hours) {
        Ok(snapshot) => (StatusCode::OK, Json(snapshot)).into_response(),
        Err(err) => app_error_response(err),
    }
}

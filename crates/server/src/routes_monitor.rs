//! Self-hosted telemetry ingest, feedback ingest, and monitor summary HTTP endpoints
//! (`crates/server/src/routes_monitor.rs`).
//!
//! All endpoints sit behind `host_and_origin_guard` and require valid `HttpOnly` session
//! cookie + `X-Noexp-Csrf` header, keeping the standalone Web shell 100% locked to local loopback.

use app::FeedbackReport;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use kernel::{AppError, FeedbackStatus};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::routes::{app_error_response, json_error_response, ServerState};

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
    if trimmed.is_empty()
        || trimmed.len() > 200
        || trimmed.contains("://")
        || trimmed.contains("..")
    {
        return None;
    }
    Some(kernel::normalize_path_separators(trimmed))
}

fn sanitize_error_code(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || trimmed.len() > 24 {
        return None;
    }
    Some(trimmed.to_string())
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
            return json_error_response(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "user_fixable",
                format!("Invalid telemetry ingest JSON: {}", rejection.body_text()),
            );
        }
    };

    let parsed: TelemetryIngestBody = match serde_json::from_value(raw_value) {
        Ok(body) => body,
        Err(err) => {
            return json_error_response(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "user_fixable",
                format!("Unsupported telemetry ingest payload: {err}"),
            );
        }
    };

    let items = match parsed {
        TelemetryIngestBody::Batch { records } => {
            const MAX_TELEMETRY_BATCH_RECORDS: usize = 500;
            if records.len() > MAX_TELEMETRY_BATCH_RECORDS {
                return json_error_response(
                    StatusCode::BAD_REQUEST,
                    "invalid_input",
                    "user_fixable",
                    format!(
                        "Telemetry batch exceeds maximum of {MAX_TELEMETRY_BATCH_RECORDS} records"
                    ),
                );
            }
            records
        }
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
            return json_error_response(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "user_fixable",
                format!("Invalid feedback ingest payload: {}", rejection.body_text()),
            );
        }
    };

    let title = app::sanitize_log_line(input.title.trim());
    if title.is_empty() || title.chars().count() > 500 {
        return json_error_response(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "user_fixable",
            "Feedback report requires a title between 1 and 500 characters",
        );
    }
    if input.description.chars().count() > 32_768
        || input
            .diagnostics_json
            .as_deref()
            .is_some_and(|d| d.len() > 262_144)
    {
        return json_error_response(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "user_fixable",
            "Feedback report description or diagnostics payload exceeds maximum size",
        );
    }

    let description = app::sanitize_log_line(input.description.trim());
    let diagnostics_json = input
        .diagnostics_json
        .filter(|s| !s.trim().is_empty())
        .map(|raw| app::sanitize_log_line(&raw))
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
    query_res: Result<Query<MonitorSummaryQuery>, QueryRejection>,
) -> Response {
    if let Err(auth_err) = state.auth.verify_session_and_csrf(&headers) {
        return auth_err.into_response();
    }
    let Query(query) = match query_res {
        Ok(q) => q,
        Err(rej) => {
            return app_error_response(AppError::InvalidInput(format!(
                "Invalid monitor summary query: {}",
                rej.body_text()
            )));
        }
    };

    let window_hours = query.window_hours.unwrap_or(24).clamp(1, 720);
    match state.ctx.store.query_monitor_dashboard(window_hours) {
        Ok(snapshot) => (StatusCode::OK, Json(snapshot)).into_response(),
        Err(err) => app_error_response(err),
    }
}

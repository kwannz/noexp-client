//! 职责：本地自托管遥测写入、反馈写入与监控摘要 HTTP 端点（`routes_monitor.rs`）。
//! 边界与依赖：归属 `crates/server`，受 `host_and_origin_guard` 与 `AuthManager`（会话+CSRF 或每进程随机 `X-Noexp-Reporter-Token`）双重保护。
//! 核心不变量/约束：严格白名单字段校验与 `kernel::redact` 脱敏，零外部遥测外发。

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
    let t = raw?.trim();
    (!t.is_empty() && t.len() <= 200 && !t.contains("://") && !t.contains(".."))
        .then(|| kernel::normalize_path_separators(t))
}

fn sanitize_error_code(raw: Option<&str>) -> Option<String> {
    let t = raw?.trim();
    (!t.is_empty() && t.len() <= 24).then(|| t.to_string())
}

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
        Err(rej) => {
            return json_error_response(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "user_fixable",
                format!("Invalid telemetry ingest JSON: {}", rej.body_text()),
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
        TelemetryIngestBody::Batch { records } if records.len() > 500 => {
            return json_error_response(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "user_fixable",
                "Telemetry batch exceeds maximum of 500 records",
            );
        }
        TelemetryIngestBody::Batch { records } => records,
        TelemetryIngestBody::Single(item) => vec![item],
    };

    let mut accepted = 0u32;
    for item in items {
        let event = item.event.trim();
        if event.is_empty() || event.len() > 64 {
            continue;
        }
        let module_path = item
            .module_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 128 && !s.contains("://"));
        let duration_ms = item
            .duration_ms
            .and_then(|d| u32::try_from(d).ok())
            .unwrap_or(0);
        if let Err(err) = state.ctx.store.record_telemetry_metric(
            event,
            sanitize_error_code(item.error_code.as_deref()).as_deref(),
            sanitize_source_file(item.source_file.as_deref()).as_deref(),
            item.source_line,
            module_path,
            duration_ms,
            item.tokens.unwrap_or(0),
        ) {
            return app_error_response(err);
        }
        accepted = accepted.saturating_add(1);
    }
    (StatusCode::OK, Json(json!({ "accepted": accepted }))).into_response()
}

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
        Err(rej) => {
            return json_error_response(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "user_fixable",
                format!("Invalid feedback ingest payload: {}", rej.body_text()),
            );
        }
    };
    let title = kernel::redact(input.title.trim());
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
    let report = FeedbackReport {
        id: input.id,
        title,
        description: kernel::redact(input.description.trim()),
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
        diagnostics_json: input
            .diagnostics_json
            .filter(|s| !s.trim().is_empty())
            .map(|raw| kernel::redact(&raw))
            .unwrap_or_else(|| "{}".to_string()),
        remote_ticket_id: None,
        remote_status: None,
        remote_error: None,
        created_at: String::new(),
        updated_at: String::new(),
    };
    match state.ctx.store.save_feedback(&report) {
        Ok(saved) => (StatusCode::OK, Json(saved)).into_response(),
        Err(err) => app_error_response(err),
    }
}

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
    match state
        .ctx
        .store
        .query_monitor_dashboard(query.window_hours.unwrap_or(24).clamp(1, 720))
    {
        Ok(snapshot) => (StatusCode::OK, Json(snapshot)).into_response(),
        Err(err) => app_error_response(err),
    }
}

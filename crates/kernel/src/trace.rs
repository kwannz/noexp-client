use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Canonical run timeline record stored in `run_trace` and rendered by the Diagnostics panel (Section 7.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RunTraceEvent {
    pub run_id: String,
    pub parent_run_id: Option<String>,
    pub conversation_id: String,
    #[ts(type = "number")]
    pub seq: u64,
    pub ts: String,
    pub phase: String,
    pub turn: u32,
    pub attempt: u32,
    pub step: u32,
    pub role: Option<String>,
    pub event: String,
    pub error_code: Option<String>,
    pub summary: String,
}

/// Frontend structured log / uncaught error entry forwarded into the unified backend log (Section 7.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ClientLogEntry {
    pub level: String,
    pub module: String,
    pub event: String,
    pub message: String,
    #[ts(optional = nullable)]
    pub run_id: Option<String>,
    #[ts(optional = nullable)]
    pub error_code: Option<String>,
    #[ts(optional = nullable)]
    pub detail: Option<String>,
}

/// Standard 4-level tracing span constructors so field names are defined once in `kernel` (Section 7.2).
pub fn run_span(run_id: &str, parent_run_id: Option<&str>, conversation_id: &str) -> tracing::Span {
    tracing::info_span!(
        "run",
        run_id = %run_id,
        parent_run_id = parent_run_id.unwrap_or(""),
        conversation_id = %conversation_id,
        duration_ms = tracing::field::Empty,
        error_code = tracing::field::Empty,
    )
}

pub fn turn_span(run_id: &str, turn: u32) -> tracing::Span {
    tracing::info_span!(
        "turn",
        run_id = %run_id,
        turn = turn,
        duration_ms = tracing::field::Empty,
        error_code = tracing::field::Empty,
    )
}

pub fn attempt_span(run_id: &str, turn: u32, attempt: u32) -> tracing::Span {
    tracing::info_span!(
        "attempt",
        run_id = %run_id,
        turn = turn,
        attempt = attempt,
        duration_ms = tracing::field::Empty,
        error_code = tracing::field::Empty,
    )
}

pub fn tool_span(run_id: &str, turn: u32, step: u32, tool: &str) -> tracing::Span {
    tracing::info_span!(
        "tool",
        run_id = %run_id,
        turn = turn,
        step = step,
        tool = %tool,
        duration_ms = tracing::field::Empty,
        error_code = tracing::field::Empty,
    )
}

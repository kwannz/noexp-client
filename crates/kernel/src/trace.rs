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

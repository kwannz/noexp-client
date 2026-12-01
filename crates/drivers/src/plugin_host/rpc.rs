//! Strictly typed untrusted JSON-RPC 2.0 frame parsing for MCP stdio plugins (M15 Card 5.2 / 5.4).
//!
//! Every stdout line emitted by a plugin child process is treated as untrusted external input
//! and deserialized into typed structs at entry. Parse errors fail only that call/line without
//! ever panicking or crashing the host process.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use kernel::{AppError, AppResult, ErrorClass, LogSink};

#[derive(Debug, Deserialize)]
pub(crate) struct InboundRpcFrame {
    #[serde(default)]
    pub(crate) jsonrpc: Option<String>,
    #[serde(default)]
    pub(crate) id: Option<Value>,
    #[serde(default)]
    pub(crate) method: Option<String>,
    #[serde(default)]
    pub(crate) params: Option<Value>,
    #[serde(default)]
    pub(crate) result: Option<Value>,
    #[serde(default)]
    pub(crate) error: Option<InboundRpcError>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct InboundRpcError {
    #[serde(default)]
    pub(crate) code: Option<i64>,
    #[serde(default)]
    pub(crate) message: Option<String>,
    #[serde(default)]
    pub(crate) data: Option<Value>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ToolsListPage {
    #[serde(default)]
    pub(crate) tools: Vec<RawToolDescriptor>,
    #[serde(default, rename = "nextCursor", alias = "next_cursor")]
    pub(crate) next_cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct RawToolDescriptor {
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) description: Option<String>,
    #[serde(default, rename = "inputSchema", alias = "input_schema")]
    pub(crate) input_schema: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct ToolCallResultPayload {
    #[serde(default, rename = "isError", alias = "is_error")]
    is_error: bool,
    #[serde(default)]
    content: Vec<ToolContentItem>,
}

#[derive(Debug, Deserialize)]
struct ToolContentItem {
    #[serde(default)]
    text: Option<String>,
}

/// Inspects an MCP `tools/call` result payload; maps `isError == true` to an explicit `PLG-008`
/// `AppError` so tool errors are never returned as success (M15 Card 5.4).
pub(crate) fn extract_tool_call_error(
    plugin_id: &str,
    tool_name: &str,
    result: &Value,
) -> Option<AppError> {
    let payload: ToolCallResultPayload = match serde_json::from_value(result.clone()) {
        Ok(p) => p,
        Err(_) => return None,
    };
    if !payload.is_error {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for item in payload.content {
        if let Some(text) = item.text {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_string());
            }
        }
    }
    let detail = if parts.is_empty() {
        "Plugin tool returned isError=true".to_string()
    } else {
        parts.join("; ")
    };
    Some(AppError::coded(
        "PLG-008",
        ErrorClass::UserFixable,
        format!("Plugin '{plugin_id}' tool '{tool_name}' failed: {detail}"),
    ))
}

#[derive(Debug)]
pub(crate) enum ParsedInboundLine {
    Notification {
        method: String,
        params: Option<Value>,
    },
    Response {
        id: u64,
        outcome: AppResult<Value>,
    },
    InvalidIdResponse {
        raw_id: Value,
    },
    ParseFailure {
        maybe_id: Option<u64>,
        error: AppError,
    },
}

pub(crate) fn emit_plugin_log(
    log_sink: Option<&Arc<dyn LogSink>>,
    level: &str,
    plugin_id: &str,
    message: &str,
) {
    if let Some(sink) = log_sink {
        sink.write_record(level, "PLG", &format!("[plugin:{plugin_id}] {message}"));
    }
    match level {
        "error" => tracing::error!(module = "PLG", plugin_id = %plugin_id, "{message}"),
        "warn" => tracing::warn!(module = "PLG", plugin_id = %plugin_id, "{message}"),
        "debug" => tracing::debug!(module = "PLG", plugin_id = %plugin_id, "{message}"),
        _other => tracing::info!(module = "PLG", plugin_id = %plugin_id, "{message}"),
    }
}

/// Parses a single untrusted stdout line from a plugin subprocess into a typed `ParsedInboundLine`.
pub(crate) fn parse_untrusted_stdout_line(plugin_id: &str, trimmed: &str) -> ParsedInboundLine {
    let frame = match serde_json::from_str::<InboundRpcFrame>(trimmed) {
        Ok(parsed) => parsed,
        Err(err) => {
            let maybe_id = match serde_json::from_str::<Value>(trimmed) {
                Ok(val) => val.get("id").and_then(Value::as_u64),
                Err(_) => None,
            };
            return ParsedInboundLine::ParseFailure {
                maybe_id,
                error: AppError::coded(
                    "PLG-005",
                    ErrorClass::UserFixable,
                    format!("Plugin '{plugin_id}' emitted invalid JSON-RPC frame: {err}"),
                ),
            };
        }
    };

    if let Some(version) = frame.jsonrpc.as_deref() {
        if version != "2.0" {
            let maybe_id = frame.id.as_ref().and_then(Value::as_u64);
            return ParsedInboundLine::ParseFailure {
                maybe_id,
                error: AppError::coded(
                    "PLG-005",
                    ErrorClass::UserFixable,
                    format!(
                        "Plugin '{plugin_id}' emitted unsupported JSON-RPC version '{version}'"
                    ),
                ),
            };
        }
    }

    match (frame.id, frame.method) {
        (None, Some(method)) => ParsedInboundLine::Notification {
            method,
            params: frame.params,
        },
        (Some(raw_id), None) => {
            let Some(rpc_id) = raw_id.as_u64() else {
                return ParsedInboundLine::InvalidIdResponse { raw_id };
            };
            if let Some(err_obj) = frame.error {
                let message = match err_obj.message.as_deref() {
                    Some(msg) if !msg.trim().is_empty() => msg.trim().to_string(),
                    _other => "unknown MCP error".to_string(),
                };
                let code_suffix = match err_obj.code {
                    Some(code) => format!(" (code {code})"),
                    None => String::new(),
                };
                let data_suffix = match err_obj.data {
                    Some(data) if !data.is_null() => format!(" [{data}]"),
                    _other => String::new(),
                };
                return ParsedInboundLine::Response {
                    id: rpc_id,
                    outcome: Err(AppError::coded(
                        "PLG-006",
                        ErrorClass::UserFixable,
                        format!("Plugin '{plugin_id}' RPC error{code_suffix}: {message}{data_suffix}"),
                    )),
                };
            }
            let result_val = match frame.result {
                Some(val) => val,
                None => Value::Null,
            };
            ParsedInboundLine::Response {
                id: rpc_id,
                outcome: Ok(result_val),
            }
        }
        (Some(raw_id), Some(method)) => {
            // Server-initiated request with an id is treated as an untrusted notification/unsupported frame.
            ParsedInboundLine::Notification {
                method: format!("server_request:{method}"),
                params: Some(serde_json::json!({ "id": raw_id, "params": frame.params })),
            }
        }
        (None, None) => ParsedInboundLine::ParseFailure {
            maybe_id: None,
            error: AppError::coded(
                "PLG-005",
                ErrorClass::UserFixable,
                format!("Plugin '{plugin_id}' emitted JSON frame missing both 'id' and 'method'"),
            ),
        },
    }
}

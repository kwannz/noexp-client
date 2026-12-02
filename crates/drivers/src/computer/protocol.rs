//! CLI argument builder and JSON envelope parser for `vercel-labs/agent-desktop`.

use serde_json::Value;

use kernel::{
    AppError, AppResult, ComputerAction, ComputerActionRequest, ComputerBounds,
    ComputerPermissionState, ComputerPermissions, ComputerWindowInfo, ErrorClass,
};

#[derive(Debug)]
pub(super) struct CliEnvelope {
    pub(super) ok: bool,
    pub(super) command: String,
    pub(super) data: Value,
    pub(super) error_code: Option<String>,
    pub(super) error_message: Option<String>,
    pub(super) delivery: Option<String>,
    pub(super) retry: Option<String>,
}

pub(super) fn classify_cli_error(code: Option<&str>) -> ErrorClass {
    match code.map(|c| c.trim().to_ascii_uppercase()).as_deref() {
        Some(
            "APP_NOT_FOUND"
            | "WINDOW_NOT_FOUND"
            | "ACTION_NOT_SUPPORTED"
            | "PERMISSION_DENIED"
            | "INVALID_ARGUMENT"
            | "STALE_REF"
            | "AMBIGUOUS_TARGET"
            | "POLICY_DENIED",
        ) => ErrorClass::UserFixable,
        _ => ErrorClass::Transient,
    }
}

pub(super) fn malformed(what: impl std::fmt::Display) -> AppError {
    AppError::coded(
        "CMP-068",
        ErrorClass::Transient,
        format!("agent-desktop returned malformed data: {what}"),
    )
}

/// An absent state is unknown; a present state must be one the protocol defines.
fn parse_permission_state(raw: Option<&Value>) -> AppResult<ComputerPermissionState> {
    let Some(raw) = raw else {
        return Ok(ComputerPermissionState::Unknown);
    };
    let text = raw
        .as_str()
        .ok_or_else(|| malformed(format!("permission state {raw} is not a string")))?;
    match text.trim().to_ascii_lowercase().as_str() {
        "granted" | "authorized" | "allowed" => Ok(ComputerPermissionState::Granted),
        "denied" | "restricted" | "not_determined" => Ok(ComputerPermissionState::Denied),
        "unknown" | "unsupported" | "not_applicable" => Ok(ComputerPermissionState::Unknown),
        other => Err(malformed(format!(
            "unrecognised permission state '{other}'"
        ))),
    }
}

pub(super) fn parse_permissions_obj(val: &Value) -> AppResult<ComputerPermissions> {
    if !val.is_object() {
        return Err(malformed("permissions is not an object"));
    }
    let read_state = |key: &str| {
        let state = match val.get(key) {
            Some(Value::Object(obj)) => obj.get("state"),
            other => other,
        };
        parse_permission_state(state)
    };
    Ok(ComputerPermissions {
        accessibility: read_state("accessibility")?,
        screen_recording: read_state("screen_recording")?,
        automation: read_state("automation")?,
    })
}

fn optional_bool(item: &Value, key: &str) -> AppResult<bool> {
    match item.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(other) => Err(malformed(format!(
            "window field '{key}' is {other}, not a boolean"
        ))),
    }
}

fn required_str<'a>(item: &'a Value, key: &str) -> AppResult<&'a str> {
    item.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| malformed(format!("window entry has no string '{key}'")))
}

fn parse_bounds(b: &Value) -> AppResult<ComputerBounds> {
    let num = |k: &str| {
        b.get(k)
            .and_then(Value::as_f64)
            .ok_or_else(|| malformed(format!("window bounds has no numeric '{k}'")))
    };
    Ok(ComputerBounds {
        x: num("x")?,
        y: num("y")?,
        width: num("width")?,
        height: num("height")?,
    })
}

/// Parses `list-windows` data; anything other than an array of well-formed windows fails
/// instead of being read as "no windows".
pub(super) fn parse_window_list(data: &Value) -> AppResult<Vec<ComputerWindowInfo>> {
    let items = data
        .as_array()
        .ok_or_else(|| malformed("list-windows data is not an array"))?;
    items
        .iter()
        .map(|item| {
            if !item.is_object() {
                return Err(malformed("window entry is not an object"));
            }
            let id = required_str(item, "id")?.trim();
            if id.is_empty() {
                return Err(malformed("window entry has an empty id"));
            }
            let title = match item.get("title") {
                None | Some(Value::Null) => "",
                Some(Value::String(t)) => t.as_str(),
                Some(other) => {
                    return Err(malformed(format!("window title {other} is not a string")))
                }
            };
            let pid = match item.get("pid") {
                None | Some(Value::Null) => 0,
                Some(v) => v
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| malformed(format!("window pid {v} is not a process id")))?,
            };
            let bounds = match item.get("bounds") {
                None | Some(Value::Null) => None,
                Some(b) => Some(parse_bounds(b)?),
            };
            Ok(ComputerWindowInfo {
                id: id.to_string(),
                app_name: required_str(item, "app_name")?.to_string(),
                title: title.to_string(),
                pid,
                visible: optional_bool(item, "visible")?,
                is_focused: optional_bool(item, "is_focused")?,
                accessible: optional_bool(item, "accessible")?,
                bounds,
            })
        })
        .collect()
}

pub(super) fn parse_envelope(stdout: &str, stderr: &str) -> AppResult<CliEnvelope> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        let err_detail = stderr.trim();
        return Err(AppError::coded(
            "CMP-060",
            ErrorClass::Transient,
            if err_detail.is_empty() {
                "agent-desktop exited without JSON output".to_string()
            } else {
                format!("agent-desktop exited without JSON output: {err_detail}")
            },
        ));
    }

    let json_line = trimmed
        .lines()
        .rev()
        .find(|line| line.trim_start().starts_with('{'))
        .unwrap_or(trimmed);

    let root: Value = serde_json::from_str(json_line).map_err(|err| {
        AppError::coded(
            "CMP-061",
            ErrorClass::Bug,
            format!("Failed to parse agent-desktop JSON envelope: {err}"),
        )
    })?;

    let ok = root
        .get("ok")
        .and_then(Value::as_bool)
        .ok_or_else(|| malformed("envelope has no boolean 'ok'"))?;
    let command = root
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let data = root.get("data").cloned().unwrap_or(Value::Null);
    let err_obj = root.get("error");
    let error_code = err_obj
        .and_then(|e| e.get("code"))
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let error_message = err_obj
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .map(ToString::to_string);

    let disposition = data
        .get("disposition")
        .or_else(|| err_obj.and_then(|e| e.get("disposition")));
    let delivery = disposition
        .and_then(|d| d.get("delivery"))
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let retry = disposition
        .and_then(|d| d.get("retry"))
        .and_then(Value::as_str)
        .map(ToString::to_string);

    Ok(CliEnvelope {
        ok,
        command,
        data,
        error_code,
        error_message,
        delivery,
        retry,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn snapshot_scope_key(
    app: Option<&str>,
    window_id: Option<&str>,
    surface: Option<&str>,
    root_ref: Option<&str>,
    interactive_only: bool,
    compact: bool,
    skeleton: bool,
    max_depth: Option<u32>,
) -> String {
    format!(
        "app={}|win={}|surf={}|root={}|i={}|c={}|s={}|d={}",
        app.map(str::trim).unwrap_or("").to_ascii_lowercase(),
        window_id.map(str::trim).unwrap_or(""),
        surface
            .map(str::trim)
            .unwrap_or("window")
            .to_ascii_lowercase(),
        root_ref.map(str::trim).unwrap_or(""),
        u8::from(interactive_only),
        u8::from(compact),
        u8::from(skeleton),
        max_depth.unwrap_or(10),
    )
}

fn require_non_empty_arg<'a>(
    raw: &'a str,
    label: &str,
    reject_leading_dash: bool,
) -> AppResult<&'a str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput(format!(
            "Computer action requires non-empty {label}"
        )));
    }
    if reject_leading_dash && trimmed.starts_with('-') {
        return Err(AppError::InvalidInput(format!(
            "Invalid {label} '{trimmed}': leading '-' is not allowed"
        )));
    }
    Ok(trimmed)
}

/// Builds `agent-desktop` CLI arguments and optional stdin payload for `ComputerActionRequest`.
/// Never emits `--headed` unless `req.headed == true`, and NEVER emits `--force` for `press`.
pub(super) fn build_action_args(
    req: &ComputerActionRequest,
) -> AppResult<(Vec<String>, Option<String>)> {
    let mut args = Vec::new();
    if req.headed {
        args.push("--headed".to_string());
    }
    let mut stdin_payload: Option<String> = None;

    match &req.action {
        ComputerAction::Click { target_ref } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("click".to_string());
            args.push(r.to_string());
        }
        ComputerAction::Type { target_ref, text } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("type".to_string());
            args.push("--stdin".to_string());
            args.push(r.to_string());
            stdin_payload = Some(text.clone());
        }
        ComputerAction::SetValue { target_ref, value } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("set-value".to_string());
            args.push("--stdin".to_string());
            args.push(r.to_string());
            stdin_payload = Some(value.clone());
        }
        ComputerAction::Clear { target_ref } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("clear".to_string());
            args.push(r.to_string());
        }
        ComputerAction::Focus { target_ref } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("focus".to_string());
            args.push(r.to_string());
        }
        ComputerAction::Select { target_ref, value } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("select".to_string());
            args.push(r.to_string());
            args.push(value.clone());
        }
        ComputerAction::Toggle { target_ref } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("toggle".to_string());
            args.push(r.to_string());
        }
        ComputerAction::Check { target_ref } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("check".to_string());
            args.push(r.to_string());
        }
        ComputerAction::Uncheck { target_ref } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("uncheck".to_string());
            args.push(r.to_string());
        }
        ComputerAction::Expand { target_ref } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("expand".to_string());
            args.push(r.to_string());
        }
        ComputerAction::Collapse { target_ref } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("collapse".to_string());
            args.push(r.to_string());
        }
        ComputerAction::Scroll {
            target_ref,
            direction,
            amount,
        } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            let dir = direction.trim().to_ascii_lowercase();
            if !matches!(dir.as_str(), "up" | "down" | "left" | "right") {
                return Err(AppError::InvalidInput(format!(
                    "Invalid scroll direction '{direction}' (expected up/down/left/right)"
                )));
            }
            args.push("scroll".to_string());
            args.push("--direction".to_string());
            args.push(dir);
            if let Some(amt) = amount {
                args.push("--amount".to_string());
                args.push((*amt).clamp(1, 50).to_string());
            }
            args.push(r.to_string());
        }
        ComputerAction::ScrollTo { target_ref } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("scroll-to".to_string());
            args.push(r.to_string());
        }
        ComputerAction::RightClick { target_ref } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("right-click".to_string());
            args.push(r.to_string());
        }
        ComputerAction::PressKey {
            combo,
            app,
            window_id,
        } => {
            let c = require_non_empty_arg(combo, "combo", false)?;
            // Reject flag-like tokens (e.g. "--force") while permitting single "-" key name
            if c.starts_with("--") || (c.starts_with('-') && c.len() > 1) {
                return Err(AppError::InvalidInput(format!("Invalid key combo '{c}'")));
            }
            args.push("press".to_string());
            let target_wid = window_id
                .as_deref()
                .or(req.window_id.as_deref())
                .map(str::trim)
                .filter(|v| !v.is_empty());
            let target_app = app
                .as_deref()
                .or(req.app.as_deref())
                .map(str::trim)
                .filter(|v| !v.is_empty());
            // Prefer --window-id alone when present to avoid AMBIGUOUS_TARGET on multi-instance apps.
            if let Some(w) = target_wid {
                args.push("--window-id".to_string());
                args.push(w.to_string());
            } else if let Some(a) = target_app {
                args.push("--app".to_string());
                args.push(a.to_string());
            }
            args.push(c.to_string());
        }
        ComputerAction::DoubleClick { target_ref } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("double-click".to_string());
            args.push(r.to_string());
        }
        ComputerAction::TripleClick { target_ref } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("triple-click".to_string());
            args.push(r.to_string());
        }
        ComputerAction::Hover { target_ref } => {
            let r = require_non_empty_arg(target_ref, "target_ref", true)?;
            args.push("hover".to_string());
            args.push(r.to_string());
        }
        ComputerAction::MouseClick {
            x,
            y,
            button,
            count,
        } => {
            args.push("mouse-click".to_string());
            args.push(format!("--xy={},{}", x.round() as i64, y.round() as i64));
            if let Some(btn) = button.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
                let lower = btn.to_ascii_lowercase();
                if !matches!(lower.as_str(), "left" | "right" | "middle") {
                    return Err(AppError::InvalidInput(format!(
                        "Invalid mouse button '{btn}' (expected left/right/middle)"
                    )));
                }
                args.push("--button".to_string());
                args.push(lower);
            }
            if let Some(cnt) = count {
                args.push("--count".to_string());
                args.push((*cnt).clamp(1, 3).to_string());
            }
        }
        ComputerAction::FocusWindow {
            app,
            window_id,
            title,
        } => {
            args.push("focus-window".to_string());
            let target_wid = window_id
                .as_deref()
                .or(req.window_id.as_deref())
                .map(str::trim)
                .filter(|v| !v.is_empty());
            if let Some(wid) = target_wid {
                args.push("--window-id".to_string());
                args.push(wid.to_string());
            } else {
                if let Some(a) = app
                    .as_deref()
                    .or(req.app.as_deref())
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                {
                    args.push("--app".to_string());
                    args.push(a.to_string());
                }
                if let Some(t) = title
                    .as_deref()
                    .or(req.window_title.as_deref())
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                {
                    args.push("--title".to_string());
                    args.push(t.to_string());
                }
            }
        }
        ComputerAction::LaunchApp { app, activate } => {
            let a = require_non_empty_arg(app, "app", true)?;
            args.push("launch".to_string());
            if *activate {
                args.push("--activate".to_string());
            }
            args.push(a.to_string());
        }
        ComputerAction::CloseApp { app, force } => {
            let a = require_non_empty_arg(app, "app", true)?;
            args.push("close-app".to_string());
            if *force {
                args.push("--force".to_string());
            }
            args.push(a.to_string());
        }
    }

    if let Some(tms) = req.timeout_ms {
        let supports_timeout_ms = matches!(
            req.action,
            ComputerAction::Click { .. }
                | ComputerAction::Type { .. }
                | ComputerAction::SetValue { .. }
                | ComputerAction::Clear { .. }
                | ComputerAction::Focus { .. }
                | ComputerAction::Select { .. }
                | ComputerAction::Toggle { .. }
                | ComputerAction::Check { .. }
                | ComputerAction::Uncheck { .. }
                | ComputerAction::Expand { .. }
                | ComputerAction::Collapse { .. }
                | ComputerAction::Scroll { .. }
                | ComputerAction::ScrollTo { .. }
                | ComputerAction::RightClick { .. }
                | ComputerAction::DoubleClick { .. }
                | ComputerAction::TripleClick { .. }
                | ComputerAction::Hover { .. }
        );
        if supports_timeout_ms {
            args.push("--timeout-ms".to_string());
            args.push(tms.clamp(500, 60_000).to_string());
        }
    }

    Ok((args, stdin_payload))
}

//! 职责：将 `ComputerActionRequest` 映射为 `cua-driver` MCP `tools/call` 参数，并封闭解析 `ActionResult`（`CUA-02..03`）。
//! 边界与依赖：位于 `crates/drivers/src/computer`，仅依赖 `crates/kernel`、`serde_json` 与 `super::protocol` 基础校验器。
//! 核心不变量/约束：`delivery_mode` 默认强制 `"background"`（仅 `req.headed == true` 传 `"foreground"`）；未知 `effect`/`route`/`delivery.mode`/`evidence`/`escalation` 一律报 `CMP-068`。

use serde_json::{json, Value};

use kernel::{AppError, AppResult, ComputerAction, ComputerActionRequest, CuaActionEffect};

use super::protocol::{
    extract_refusal, malformed, opt_str, opt_u64, parse_element_token, req_obj, req_str,
    McpToolReply,
};

#[derive(Debug)]
pub(super) struct CuaActionCall {
    pub(super) tool_name: &'static str,
    pub(super) arguments: Value,
    pub(super) activate_after_launch: bool,
}

#[derive(Debug)]
pub(super) struct ParsedCuaActionResult {
    pub(super) ok: bool,
    pub(super) effect: CuaActionEffect,
    pub(super) delivery_mode: Option<String>,
    pub(super) retry: Option<String>,
    pub(super) proven_by_evidence: bool,
    pub(super) noop_hint: Option<String>,
    pub(super) opened_surfaces: Vec<String>,
    pub(super) error_code: Option<String>,
    pub(super) error_message: Option<String>,
    pub(super) launched_pid: Option<u32>,
    pub(super) raw_data: Option<Value>,
}

pub(super) fn action_element_token(action: &ComputerAction) -> Option<&str> {
    match action {
        ComputerAction::Click { target_ref }
        | ComputerAction::DoubleClick { target_ref }
        | ComputerAction::TripleClick { target_ref }
        | ComputerAction::RightClick { target_ref }
        | ComputerAction::Hover { target_ref }
        | ComputerAction::Focus { target_ref }
        | ComputerAction::Toggle { target_ref }
        | ComputerAction::Check { target_ref }
        | ComputerAction::Uncheck { target_ref }
        | ComputerAction::Expand { target_ref }
        | ComputerAction::Collapse { target_ref }
        | ComputerAction::Type { target_ref, .. }
        | ComputerAction::SetValue { target_ref, .. }
        | ComputerAction::Select { target_ref, .. }
        | ComputerAction::Clear { target_ref }
        | ComputerAction::Scroll { target_ref, .. }
        | ComputerAction::ScrollTo { target_ref } => Some(target_ref.as_str()),
        _ => None,
    }
}

fn require_element_token(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || parse_element_token(trimmed).is_none() {
        return Err(AppError::InvalidInput(format!(
            "Invalid element_token '{trimmed}' (expected s<8-hex>:<index>)"
        )));
    }
    Ok(trimmed.to_string())
}

fn require_non_empty_name<'a>(raw: &'a str, label: &str) -> AppResult<&'a str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Err(AppError::InvalidInput(format!(
            "Invalid {label} '{trimmed}'"
        )));
    }
    Ok(trimmed)
}

fn validate_button(button: Option<&str>) -> AppResult<Option<String>> {
    let Some(btn) = button.map(str::trim).filter(|b| !b.is_empty()) else {
        return Ok(None);
    };
    let lower = btn.to_ascii_lowercase();
    match lower.as_str() {
        "left" | "right" | "middle" => Ok(Some(lower)),
        _ => Err(AppError::InvalidInput(format!(
            "Invalid mouse button '{btn}' (expected left/right/middle)"
        ))),
    }
}

fn attach_scope_target(args: &mut Value, resolved_target: Option<(u32, u64)>) {
    if let Some((pid, wid)) = resolved_target {
        args["pid"] = Value::from(pid);
        args["window_id"] = Value::from(wid);
        args["target"] = json!({ "kind": "window", "pid": pid, "window_id": wid });
    } else {
        args["scope"] = Value::String("desktop".into());
        args["target"] = json!({ "kind": "desktop", "display_id": "primary" });
    }
}

fn elem_call(
    tool_name: &'static str,
    target_ref: &str,
    delivery_mode: Option<&str>,
    target: Option<(u32, u64)>,
    mut extra: Value,
) -> AppResult<CuaActionCall> {
    let tok = require_element_token(target_ref)?;
    extra["element_token"] = Value::String(tok);
    if let Some(dm) = delivery_mode {
        extra["delivery_mode"] = Value::String(dm.into());
    }
    if let Some((pid, wid)) = target {
        extra["target"] = json!({ "kind": "window", "pid": pid, "window_id": wid });
    }
    Ok(CuaActionCall {
        tool_name,
        arguments: extra,
        activate_after_launch: false,
    })
}

pub(super) fn build_cua_action_call(
    req: &ComputerActionRequest,
    resolved_target: Option<(u32, u64)>,
) -> AppResult<CuaActionCall> {
    let dm = if req.headed {
        "foreground"
    } else {
        "background"
    };
    match &req.action {
        ComputerAction::Click { target_ref } => {
            elem_call("click", target_ref, Some(dm), resolved_target, json!({}))
        }
        ComputerAction::DoubleClick { target_ref } => {
            elem_call("double_click", target_ref, Some(dm), None, json!({}))
        }
        ComputerAction::TripleClick { target_ref } => elem_call(
            "click",
            target_ref,
            Some(dm),
            resolved_target,
            json!({"count": 3}),
        ),
        ComputerAction::RightClick { target_ref } => {
            elem_call("right_click", target_ref, Some(dm), None, json!({}))
        }
        ComputerAction::Hover { target_ref } => elem_call(
            "click",
            target_ref,
            Some(dm),
            resolved_target,
            json!({"action": "show_alternate_ui"}),
        ),
        ComputerAction::Focus { target_ref }
        | ComputerAction::Toggle { target_ref }
        | ComputerAction::Check { target_ref }
        | ComputerAction::Uncheck { target_ref }
        | ComputerAction::Expand { target_ref }
        | ComputerAction::Collapse { target_ref } => elem_call(
            "click",
            target_ref,
            Some(dm),
            resolved_target,
            json!({"action": "press"}),
        ),
        ComputerAction::Type { target_ref, text } => elem_call(
            "type_text",
            target_ref,
            Some(dm),
            resolved_target,
            json!({"text": text, "literal": true}),
        ),
        ComputerAction::SetValue { target_ref, value }
        | ComputerAction::Select { target_ref, value } => {
            elem_call("set_value", target_ref, None, None, json!({"value": value}))
        }
        ComputerAction::Clear { target_ref } => {
            elem_call("set_value", target_ref, None, None, json!({"value": ""}))
        }
        ComputerAction::Scroll {
            target_ref,
            direction,
            amount,
        } => {
            let dir = direction.trim().to_ascii_lowercase();
            if !matches!(dir.as_str(), "up" | "down" | "left" | "right") {
                return Err(AppError::InvalidInput(format!(
                    "Invalid scroll direction '{direction}'"
                )));
            }
            let mut extra = json!({"direction": dir});
            if let Some(amt) = amount {
                extra["amount"] = Value::from((*amt).clamp(1, 50));
            }
            elem_call("scroll", target_ref, Some(dm), resolved_target, extra)
        }
        ComputerAction::ScrollTo { target_ref } => elem_call(
            "scroll",
            target_ref,
            Some(dm),
            resolved_target,
            json!({"direction": "down", "amount": 1}),
        ),
        ComputerAction::PressKey { combo, .. } => {
            let trimmed = combo.trim();
            if trimmed.is_empty()
                || trimmed.starts_with("--")
                || (trimmed.starts_with('-') && trimmed.len() > 1)
            {
                return Err(AppError::InvalidInput(format!(
                    "Invalid key combo '{trimmed}'"
                )));
            }
            let parts: Vec<String> = if trimmed == "+" {
                vec!["+".into()]
            } else {
                trimmed
                    .split('+')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_ascii_lowercase)
                    .collect()
            };
            if parts.is_empty() {
                return Err(AppError::InvalidInput(format!(
                    "Invalid key combo '{trimmed}'"
                )));
            }
            let (tool_name, mut args) = if parts.len() >= 2 {
                ("hotkey", json!({ "keys": parts, "delivery_mode": dm }))
            } else {
                ("press_key", json!({ "key": parts[0], "delivery_mode": dm }))
            };
            attach_scope_target(&mut args, resolved_target);
            Ok(CuaActionCall {
                tool_name,
                arguments: args,
                activate_after_launch: false,
            })
        }
        ComputerAction::MouseClick {
            x,
            y,
            button,
            count,
        } => {
            let mut args = json!({ "x": x, "y": y, "delivery_mode": dm });
            if let Some(b) = validate_button(button.as_deref())? {
                args["button"] = Value::String(b);
            }
            if let Some(c) = count {
                args["count"] = Value::from((*c).clamp(1, 3));
            }
            attach_scope_target(&mut args, resolved_target);
            Ok(CuaActionCall {
                tool_name: "click",
                arguments: args,
                activate_after_launch: false,
            })
        }
        ComputerAction::Drag {
            from_x,
            from_y,
            to_x,
            to_y,
            button,
        } => {
            let mut args = json!({
                "from_x": from_x,
                "from_y": from_y,
                "to_x": to_x,
                "to_y": to_y,
                "delivery_mode": dm,
            });
            if let Some(b) = validate_button(button.as_deref())? {
                args["button"] = Value::String(b);
            }
            attach_scope_target(&mut args, resolved_target);
            Ok(CuaActionCall {
                tool_name: "drag",
                arguments: args,
                activate_after_launch: false,
            })
        }
        ComputerAction::FocusWindow { .. } => {
            let (pid, wid) = resolved_target.ok_or_else(|| {
                AppError::InvalidInput("FocusWindow requires a resolved target window".into())
            })?;
            Ok(CuaActionCall {
                tool_name: "bring_to_front",
                arguments: json!({ "pid": pid, "window_id": wid }),
                activate_after_launch: false,
            })
        }
        ComputerAction::LaunchApp { app, activate } => {
            let cleaned = require_non_empty_name(app, "app")?;
            let is_bundle = !cleaned.contains(['/', '\\'])
                && !cleaned.ends_with(".app")
                && !cleaned.ends_with(".exe")
                && cleaned.split('.').count() >= 3
                && cleaned
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
            let args = if is_bundle {
                json!({ "bundle_id": cleaned })
            } else {
                json!({ "name": cleaned })
            };
            Ok(CuaActionCall {
                tool_name: "launch_app",
                arguments: args,
                activate_after_launch: *activate,
            })
        }
        ComputerAction::CloseApp { app, force } => {
            require_non_empty_name(app, "app")?;
            let (pid, wid) = resolved_target.ok_or_else(|| {
                AppError::InvalidInput(format!(
                    "Cannot close '{app}': no live process/window found"
                ))
            })?;
            if *force {
                Ok(CuaActionCall {
                    tool_name: "kill_app",
                    arguments: json!({ "pid": pid }),
                    activate_after_launch: false,
                })
            } else {
                let keys = if cfg!(target_os = "macos") {
                    vec!["cmd", "q"]
                } else {
                    vec!["alt", "f4"]
                };
                let mut args = json!({ "keys": keys, "delivery_mode": dm });
                attach_scope_target(&mut args, Some((pid, wid)));
                Ok(CuaActionCall {
                    tool_name: "hotkey",
                    arguments: args,
                    activate_after_launch: false,
                })
            }
        }
    }
}

pub(super) fn parse_cua_action_reply(
    tool_name: &str,
    reply: &McpToolReply,
    extract_surfaces: impl FnOnce(&Value) -> Vec<String>,
) -> AppResult<ParsedCuaActionResult> {
    let Some(sc) = &reply.structured else {
        if reply.is_error {
            let msg = reply.text.clone().ok_or_else(|| {
                malformed("MCP tool error had neither structuredContent nor text")
            })?;
            return Ok(ParsedCuaActionResult {
                ok: false,
                effect: CuaActionEffect::Refused,
                delivery_mode: Some("not_applicable".into()),
                retry: Some("safe".into()),
                proven_by_evidence: false,
                noop_hint: None,
                opened_surfaces: Vec::new(),
                error_code: Some("MCP_TOOL_ERROR".into()),
                error_message: Some(msg),
                launched_pid: None,
                raw_data: None,
            });
        }
        return Err(malformed(format!(
            "tool '{tool_name}' returned no structuredContent"
        )));
    };

    let obj = req_obj(sc, "action structuredContent")?;
    if obj.contains_key("refusal")
        || opt_str(obj, "status")? == Some("refused")
        || (reply.is_error && !obj.contains_key("effect"))
    {
        let (code, message) = extract_refusal(reply, "REFUSED")?;
        return Ok(ParsedCuaActionResult {
            ok: false,
            effect: CuaActionEffect::Refused,
            delivery_mode: Some("not_applicable".into()),
            retry: Some("safe".into()),
            proven_by_evidence: false,
            noop_hint: None,
            opened_surfaces: Vec::new(),
            error_code: Some(code),
            error_message: Some(message),
            launched_pid: None,
            raw_data: Some(sc.clone()),
        });
    }

    if matches!(tool_name, "launch_app" | "bring_to_front" | "kill_app")
        && !obj.contains_key("effect")
    {
        let pid_u64 = opt_u64(obj, "pid")?.ok_or_else(|| {
            malformed(format!(
                "{tool_name} structuredContent has no integer 'pid'"
            ))
        })?;
        let pid = u32::try_from(pid_u64).map_err(|_| malformed("pid overflows u32"))?;
        return Ok(ParsedCuaActionResult {
            ok: !reply.is_error,
            effect: CuaActionEffect::Confirmed,
            delivery_mode: Some(
                if tool_name == "bring_to_front" {
                    "foreground"
                } else {
                    "background"
                }
                .into(),
            ),
            retry: Some("unsafe".into()),
            proven_by_evidence: true,
            noop_hint: None,
            opened_surfaces: extract_surfaces(sc),
            error_code: None,
            error_message: None,
            launched_pid: Some(pid),
            raw_data: Some(sc.clone()),
        });
    }

    let effect = match req_str(obj, "effect", "ActionResult")? {
        "confirmed" => CuaActionEffect::Confirmed,
        "partial" => CuaActionEffect::Partial,
        "unverifiable" => CuaActionEffect::Unverifiable,
        "suspected_noop" => CuaActionEffect::SuspectedNoop,
        "refused" => CuaActionEffect::Refused,
        other => return Err(malformed(format!("unknown ActionResult.effect '{other}'"))),
    };
    let route = req_str(obj, "route", "ActionResult")?;
    if !matches!(
        route,
        "accessibility"
            | "synthetic_events"
            | "global_input"
            | "system_api"
            | "dom"
            | "trusted_input"
    ) {
        return Err(malformed(format!("unknown ActionResult.route '{route}'")));
    }

    let delivery_mode = match obj.get("delivery") {
        None | Some(Value::Null) => None,
        Some(d_val) => {
            let d = req_obj(d_val, "ActionResult.delivery")?;
            let mode = req_str(d, "mode", "ActionResult.delivery")?;
            if !matches!(
                mode,
                "background" | "foreground" | "not_applicable" | "unknown"
            ) {
                return Err(malformed(format!(
                    "unknown ActionResult.delivery.mode '{mode}'"
                )));
            }
            opt_u64(d, "delivered_count")?;
            Some(mode.to_string())
        }
    };

    let mut proven_by_evidence = false;
    if let Some(ev_val) = obj.get("evidence").filter(|v| !v.is_null()) {
        let ev_arr = ev_val
            .as_array()
            .ok_or_else(|| malformed("ActionResult.evidence is not an array"))?;
        for ev in ev_arr {
            let ev_obj = req_obj(ev, "ActionResult.evidence item")?;
            let kind = req_str(ev_obj, "kind", "ActionResult.evidence item")?;
            if !matches!(kind, "value_readback" | "window_change") {
                return Err(malformed(format!(
                    "unknown ActionResult.evidence.kind '{kind}'"
                )));
            }
            opt_str(ev_obj, "detail")?;
            proven_by_evidence = true;
        }
    }

    let mut escalation_note = None;
    if let Some(esc_val) = obj.get("escalation").filter(|v| !v.is_null()) {
        let esc = req_obj(esc_val, "ActionResult.escalation")?;
        let target = req_str(esc, "target", "ActionResult.escalation")?;
        if !matches!(target, "pixel" | "foreground" | "page" | "session") {
            return Err(malformed(format!(
                "unknown ActionResult.escalation.target '{target}'"
            )));
        }
        let reason = req_str(esc, "reason", "ActionResult.escalation")?;
        if !matches!(
            reason,
            "route_unavailable"
                | "delivery_failed"
                | "effect_unconfirmed"
                | "suspected_noop"
                | "permission_required"
        ) {
            return Err(malformed(format!(
                "unknown ActionResult.escalation.reason '{reason}'"
            )));
        }
        escalation_note = Some(format!("escalation={target} ({reason})"));
    }

    let (mut error_code, mut error_message) = (None, None);
    if let Some(err_val) = obj.get("error").filter(|v| !v.is_null()) {
        let e = req_obj(err_val, "ActionResult.error")?;
        let code = req_str(e, "code", "ActionResult.error")?.trim();
        if code.is_empty() {
            return Err(malformed("ActionResult.error.code is empty"));
        }
        error_code = Some(code.to_string());
        error_message = opt_str(e, "hint")?
            .or(opt_str(obj, "hint")?)
            .or(opt_str(obj, "summary")?)
            .map(String::from)
            .or_else(|| reply.text.clone());
    }

    let summary_or_hint = opt_str(obj, "hint")?
        .or(opt_str(obj, "summary")?)
        .map(String::from)
        .or(escalation_note);
    let ok = !reply.is_error && effect != CuaActionEffect::Refused;
    if !ok && error_code.is_none() {
        error_code = Some("ACTION_REFUSED".into());
        error_message = summary_or_hint.clone().or_else(|| reply.text.clone());
    }

    Ok(ParsedCuaActionResult {
        ok,
        effect,
        delivery_mode,
        retry: Some(
            if effect == CuaActionEffect::Refused {
                "safe"
            } else {
                "unsafe"
            }
            .into(),
        ),
        proven_by_evidence,
        noop_hint: summary_or_hint,
        opened_surfaces: extract_surfaces(sc),
        error_code,
        error_message,
        launched_pid: None,
        raw_data: Some(sc.clone()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_builder_defaults_to_background_and_escalates_only_when_headed() {
        let bg = build_cua_action_call(
            &ComputerActionRequest {
                action: ComputerAction::Click {
                    target_ref: "s00000001:4".to_string(),
                },
                app: Some("Calculator".to_string()),
                window_id: None,
                window_title: None,
                target_label: None,
                headed: false,
                verify_effect: true,
                timeout_ms: None,
            },
            Some((4242, 101)),
        )
        .expect("bg click");
        assert_eq!(bg.tool_name, "click");
        assert_eq!(bg.arguments["delivery_mode"], "background");
        assert_eq!(bg.arguments["element_token"], "s00000001:4");
        assert_eq!(
            bg.arguments["target"],
            json!({ "kind": "window", "pid": 4242, "window_id": 101 })
        );

        let hk = build_cua_action_call(
            &ComputerActionRequest {
                action: ComputerAction::PressKey {
                    combo: "cmd+c".to_string(),
                    app: Some("Notes".to_string()),
                    window_id: None,
                },
                app: None,
                window_id: None,
                window_title: None,
                target_label: None,
                headed: false,
                verify_effect: true,
                timeout_ms: None,
            },
            Some((500, 202)),
        )
        .expect("hotkey");
        assert_eq!(hk.tool_name, "hotkey");
        assert_eq!(hk.arguments["delivery_mode"], "background");
        assert_eq!(hk.arguments["keys"], json!(["cmd", "c"]));

        let fg = build_cua_action_call(
            &ComputerActionRequest {
                action: ComputerAction::MouseClick {
                    x: 120.0,
                    y: 88.0,
                    button: Some("left".to_string()),
                    count: Some(1),
                },
                app: None,
                window_id: None,
                window_title: None,
                target_label: None,
                headed: true,
                verify_effect: false,
                timeout_ms: None,
            },
            Some((4242, 101)),
        )
        .expect("fg click");
        assert_eq!(fg.tool_name, "click");
        assert_eq!(fg.arguments["delivery_mode"], "foreground");

        let bad_tok = build_cua_action_call(
            &ComputerActionRequest {
                action: ComputerAction::Click {
                    target_ref: "@legacy:e1".to_string(),
                },
                app: None,
                window_id: None,
                window_title: None,
                target_label: None,
                headed: false,
                verify_effect: false,
                timeout_ms: None,
            },
            None,
        );
        assert!(matches!(bad_tok, Err(AppError::InvalidInput(_))));
    }
}

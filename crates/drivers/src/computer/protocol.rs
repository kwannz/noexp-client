//! 职责：实现 `cua-driver` MCP `2025-06-18` 工具参数构造与封闭响应解析（`CMP-068` 边界校验）。
//! 边界与依赖：位于 `crates/drivers/src/computer`，仅依赖 `crates/kernel` 与 `serde_json`。
//! 核心不变量/约束：动作 `delivery_mode` 默认强制 `"background"`（仅 `req.headed == true` 传 `"foreground"`）；任何未知枚举、缺失字段或类型不匹配一律报 `CMP-068`。

use std::collections::{HashMap, HashSet};

use serde_json::{json, Map, Value};

use kernel::{
    AppError, AppResult, ComputerBounds, ComputerPermissionState, ComputerPermissions,
    ComputerWindowInfo, ErrorClass,
};

pub(super) const MCP_PROTOCOL_VERSION: &str = "2025-06-18";

#[derive(Debug)]
pub(super) struct McpToolReply {
    pub(super) is_error: bool,
    pub(super) structured: Option<Value>,
    pub(super) text: Option<String>,
    pub(super) image_png_base64: Option<String>,
}

#[derive(Debug)]
pub(super) struct ParsedWindowSnapshot {
    pub(super) snapshot_id: String,
    pub(super) app: String,
    pub(super) window_id: String,
    pub(super) pid: u32,
    pub(super) window_id_num: u64,
    pub(super) complete: bool,
    pub(super) ref_count: u32,
    pub(super) tree: Value,
}

pub(super) struct ParsedHealthReport {
    pub(super) overall: String,
    pub(super) version: Option<String>,
    pub(super) platform: Option<String>,
    pub(super) failure_detail: Option<String>,
}

pub(super) struct ParsedWindowEntry {
    pub(super) info: ComputerWindowInfo,
    pub(super) window_id_num: u64,
}

pub(super) fn malformed(what: impl std::fmt::Display) -> AppError {
    AppError::coded(
        "CMP-068",
        ErrorClass::Transient,
        format!("cua-driver returned malformed data: {what}"),
    )
}

pub(super) fn classify_cua_error(code: Option<&str>) -> ErrorClass {
    match code.map(|c| c.trim().to_ascii_lowercase()).as_deref() {
        Some(
            "app_not_found"
            | "window_not_found"
            | "window_id_not_found"
            | "window_owner_pid_mismatch"
            | "ambiguous_window_target"
            | "ambiguous_target"
            | "stale_element_token"
            | "stale_ref"
            | "stale_revision"
            | "action_not_supported"
            | "background_unavailable"
            | "select_menu_would_raise_window"
            | "target_focus_unconfirmed"
            | "automation_consent_required"
            | "permission_denied"
            | "invalid_argument"
            | "policy_denied",
        ) => ErrorClass::UserFixable,
        _ => ErrorClass::Transient,
    }
}

pub(super) fn is_valid_snapshot_id(sid: &str) -> bool {
    sid.strip_prefix('s').is_some_and(|hex| {
        hex.len() == 8
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

pub(super) fn parse_element_token(raw: &str) -> Option<(&str, &str)> {
    let (sid, idx) = raw.trim().split_once(':')?;
    (is_valid_snapshot_id(sid) && !idx.is_empty() && idx.bytes().all(|b| b.is_ascii_digit()))
        .then_some((sid, idx))
}

pub(super) fn req_obj<'a>(val: &'a Value, ctx: &str) -> AppResult<&'a Map<String, Value>> {
    val.as_object()
        .ok_or_else(|| malformed(format!("{ctx} is not an object")))
}

pub(super) fn req_str<'a>(obj: &'a Map<String, Value>, key: &str, ctx: &str) -> AppResult<&'a str> {
    obj.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| malformed(format!("{ctx} has no string '{key}'")))
}

pub(super) fn opt_str<'a>(obj: &'a Map<String, Value>, key: &str) -> AppResult<Option<&'a str>> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(other) => Err(malformed(format!("field '{key}' is {other}, not a string"))),
    }
}

fn opt_bool(obj: &Map<String, Value>, key: &str) -> AppResult<Option<bool>> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(other) => Err(malformed(format!(
            "field '{key}' is {other}, not a boolean"
        ))),
    }
}

pub(super) fn opt_u64(obj: &Map<String, Value>, key: &str) -> AppResult<Option<u64>> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .map(Some)
            .ok_or_else(|| malformed(format!("field '{key}' is {v}, not an unsigned integer"))),
    }
}

pub(super) fn parse_mcp_initialize_result(result: &Value) -> AppResult<Option<String>> {
    let obj = req_obj(result, "MCP initialize result")?;
    if req_str(obj, "protocolVersion", "MCP initialize result")?
        .trim()
        .is_empty()
    {
        return Err(malformed("MCP initialize protocolVersion is empty"));
    }
    match obj.get("serverInfo") {
        None | Some(Value::Null) => Ok(None),
        Some(info_val) => {
            let info = req_obj(info_val, "MCP serverInfo")?;
            Ok(opt_str(info, "version")?
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from))
        }
    }
}

pub(super) fn parse_mcp_tool_reply(result: &Value) -> AppResult<McpToolReply> {
    let obj = req_obj(result, "MCP tools/call result")?;
    let is_error = opt_bool(obj, "isError")?.unwrap_or(false);
    let structured = match obj.get("structuredContent") {
        None | Some(Value::Null) => None,
        Some(val @ Value::Object(_)) => Some(val.clone()),
        Some(other) => {
            return Err(malformed(format!(
                "MCP structuredContent {other} is not an object"
            )))
        }
    };
    let mut texts = Vec::new();
    let mut image_png_base64 = None;
    if let Some(content_val) = obj.get("content") {
        let items = content_val
            .as_array()
            .ok_or_else(|| malformed("MCP content is not an array"))?;
        for item in items {
            let block = req_obj(item, "MCP content item")?;
            match req_str(block, "type", "MCP content item")? {
                "text" => {
                    let t = req_str(block, "text", "MCP text content")?;
                    if !t.trim().is_empty() {
                        texts.push(t.trim().to_string());
                    }
                }
                "image" => {
                    let mime = req_str(block, "mimeType", "MCP image content")?;
                    if mime != "image/png" {
                        return Err(malformed(format!(
                            "unsupported screenshot mimeType '{mime}' (expected 'image/png')"
                        )));
                    }
                    let data = req_str(block, "data", "MCP image content")?.trim();
                    if data.is_empty() {
                        return Err(malformed("MCP image content has empty base64 data"));
                    }
                    image_png_base64 = Some(data.to_string());
                }
                _ => {}
            }
        }
    }
    Ok(McpToolReply {
        is_error,
        structured,
        text: (!texts.is_empty()).then(|| texts.join("\n")),
        image_png_base64,
    })
}

fn parse_permission_field(raw: Option<&Value>, name: &str) -> AppResult<ComputerPermissionState> {
    match raw {
        None | Some(Value::Null) => Ok(ComputerPermissionState::Unknown),
        Some(Value::Bool(true)) => Ok(ComputerPermissionState::Granted),
        Some(Value::Bool(false)) => Ok(ComputerPermissionState::Denied),
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "granted" | "authorized" | "allowed" | "pass" => Ok(ComputerPermissionState::Granted),
            "denied" | "restricted" | "not_determined" | "fail" => {
                Ok(ComputerPermissionState::Denied)
            }
            "unknown" | "unsupported" | "not_applicable" | "skip" => {
                Ok(ComputerPermissionState::Unknown)
            }
            other => Err(malformed(format!(
                "unrecognised permission state '{other}' for '{name}'"
            ))),
        },
        Some(Value::Object(obj)) => parse_permission_field(obj.get("state"), name),
        Some(other) => Err(malformed(format!(
            "permission '{name}' has invalid value {other}"
        ))),
    }
}

pub(super) fn parse_cua_permissions(sc: &Value) -> AppResult<ComputerPermissions> {
    let obj = req_obj(sc, "check_permissions structuredContent")?;
    let source = match obj.get("permissions") {
        Some(nested) => req_obj(nested, "permissions")?,
        None => obj,
    };
    Ok(ComputerPermissions {
        accessibility: parse_permission_field(source.get("accessibility"), "accessibility")?,
        screen_recording: parse_permission_field(
            source.get("screen_recording"),
            "screen_recording",
        )?,
        automation: parse_permission_field(source.get("automation"), "automation")?,
    })
}

pub(super) fn parse_health_report(sc: &Value) -> AppResult<ParsedHealthReport> {
    let obj = req_obj(sc, "health_report structuredContent")?;
    let overall = req_str(obj, "overall", "health_report")?;
    if !matches!(overall, "ok" | "degraded" | "failed") {
        return Err(malformed(format!(
            "health_report has unrecognised overall='{overall}'"
        )));
    }
    let version = opt_str(obj, "driver_version")?
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let platform = opt_str(obj, "platform")?
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let mut failure_detail = None;
    if let Some(checks_val) = obj.get("checks") {
        let checks = checks_val
            .as_array()
            .ok_or_else(|| malformed("health_report checks is not an array"))?;
        for check in checks {
            let c_obj = req_obj(check, "health_report check")?;
            let status = req_str(c_obj, "status", "health_report check")?;
            if !matches!(status, "pass" | "fail" | "skip") {
                return Err(malformed(format!(
                    "health_report check has unknown status '{status}'"
                )));
            }
            if status == "fail" && failure_detail.is_none() {
                failure_detail = opt_str(c_obj, "message")?.map(String::from);
            }
        }
    }
    Ok(ParsedHealthReport {
        overall: overall.to_string(),
        version,
        platform,
        failure_detail,
    })
}

pub(super) fn extract_refusal(
    reply: &McpToolReply,
    default_code: &str,
) -> AppResult<(String, String)> {
    if let Some(sc) = &reply.structured {
        let obj = req_obj(sc, "error structuredContent")?;
        if let Some(ref_val) = obj.get("refusal") {
            let r = req_obj(ref_val, "refusal")?;
            let code = req_str(r, "code", "refusal")?.trim();
            if code.is_empty() {
                return Err(malformed("refusal.code is empty"));
            }
            let message = req_str(r, "message", "refusal")?;
            return Ok((code.to_string(), message.to_string()));
        }
        if let Some(err_val) = obj.get("error") {
            let e = req_obj(err_val, "error")?;
            let code = req_str(e, "code", "error")?.trim();
            if code.is_empty() {
                return Err(malformed("error.code is empty"));
            }
            let msg = opt_str(e, "message")?
                .or(opt_str(e, "hint")?)
                .or(opt_str(obj, "summary")?)
                .or(reply.text.as_deref())
                .unwrap_or(code);
            return Ok((code.to_string(), msg.to_string()));
        }
        if let Some(code) = opt_str(obj, "code")?.filter(|s| !s.trim().is_empty()) {
            let msg = opt_str(obj, "message")?
                .or(reply.text.as_deref())
                .unwrap_or(code);
            return Ok((code.to_string(), msg.to_string()));
        }
    }
    if let Some(text) = &reply.text {
        return Ok((default_code.to_string(), text.clone()));
    }
    Err(malformed("tool failed without refusal or error message"))
}

fn parse_bounds_obj(raw: &Value) -> AppResult<ComputerBounds> {
    let obj = req_obj(raw, "bounds")?;
    let num = |k1: &str, k2: &str| {
        obj.get(k1)
            .or_else(|| obj.get(k2))
            .and_then(Value::as_f64)
            .ok_or_else(|| malformed(format!("bounds has no numeric '{k1}'")))
    };
    Ok(ComputerBounds {
        x: num("x", "x")?,
        y: num("y", "y")?,
        width: num("width", "w")?,
        height: num("height", "h")?,
    })
}

fn parse_window_id_value(raw: Option<&Value>) -> AppResult<(String, u64)> {
    match raw {
        Some(Value::Number(n)) => {
            let id_num = n
                .as_u64()
                .ok_or_else(|| malformed(format!("window_id {n} is invalid")))?;
            Ok((id_num.to_string(), id_num))
        }
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Err(malformed("window entry has an empty window_id"));
            }
            let id_num = trimmed
                .parse::<u64>()
                .ok()
                .or_else(|| trimmed.strip_prefix("w-")?.parse::<u64>().ok())
                .ok_or_else(|| malformed(format!("window_id '{trimmed}' is not numeric")))?;
            Ok((trimmed.to_string(), id_num))
        }
        Some(other) => Err(malformed(format!(
            "window_id {other} is not integer/string"
        ))),
        None => Err(malformed("window entry has no window_id")),
    }
}

pub(super) fn parse_window_list(
    sc: &Value,
    global_scope: bool,
) -> AppResult<Vec<ParsedWindowEntry>> {
    let root = req_obj(sc, "list_windows structuredContent")?;
    let items = root
        .get("windows")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("list_windows structuredContent has no 'windows' array"))?;

    let mut raw_list: Vec<(ComputerWindowInfo, u64, Option<bool>, Option<i64>)> =
        Vec::with_capacity(items.len());
    for item in items {
        let obj = req_obj(item, "window entry")?;
        if opt_str(obj, "kind")? == Some("window_sharing_indicator") {
            continue;
        }
        let (id, wid_num) = parse_window_id_value(obj.get("window_id").or_else(|| obj.get("id")))?;
        let app_name = req_str(obj, "app_name", "window entry")?.to_string();
        let title = opt_str(obj, "title")?.unwrap_or("").to_string();
        let pid = match opt_u64(obj, "pid")? {
            None => 0,
            Some(n) => u32::try_from(n).map_err(|_| malformed(format!("pid {n} overflows u32")))?,
        };
        let minimized = opt_bool(obj, "minimized")?.unwrap_or(false);
        let on_screen = opt_bool(obj, "is_on_screen")?
            .or(opt_bool(obj, "visible")?)
            .unwrap_or(!minimized);
        let explicit_focus = opt_bool(obj, "focused")?.or(opt_bool(obj, "is_focused")?);
        let accessible = opt_bool(obj, "accessible")?.unwrap_or(true);
        let z_index = match obj.get("z_index") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_i64()
                    .ok_or_else(|| malformed("window z_index is not i64"))?,
            ),
        };
        let bounds = match obj.get("bounds").or_else(|| obj.get("rect")) {
            None | Some(Value::Null) => None,
            Some(b) => Some(parse_bounds_obj(b)?),
        };
        raw_list.push((
            ComputerWindowInfo {
                id,
                app_name,
                title,
                pid,
                visible: on_screen && !minimized,
                is_focused: explicit_focus.unwrap_or(false),
                accessible,
                bounds,
            },
            wid_num,
            explicit_focus,
            z_index,
        ));
    }

    if raw_list.iter().all(|(_, _, f, _)| f.is_none()) && global_scope {
        if let Some(top_z) = raw_list
            .iter()
            .filter(|w| w.0.visible)
            .filter_map(|w| w.3)
            .max()
        {
            let matches: Vec<usize> = raw_list
                .iter()
                .enumerate()
                .filter(|(_, w)| w.0.visible && w.3 == Some(top_z))
                .map(|(i, _)| i)
                .collect();
            if let [sole] = matches.as_slice() {
                raw_list[*sole].0.is_focused = true;
            }
        }
    }

    Ok(raw_list
        .into_iter()
        .map(|(info, window_id_num, _, _)| ParsedWindowEntry {
            info,
            window_id_num,
        })
        .collect())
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
        max_depth.unwrap_or(25),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn parse_window_snapshot(
    sc: &Value,
    fallback_app: Option<&str>,
    fallback_wid: Option<&str>,
    interactive_only: bool,
    skeleton: bool,
    max_depth: Option<u32>,
    include_bounds: bool,
) -> AppResult<ParsedWindowSnapshot> {
    let root = req_obj(sc, "get_window_state structuredContent")?;
    let snapshot_id = req_str(root, "snapshot_id", "get_window_state")?;
    if !is_valid_snapshot_id(snapshot_id) {
        return Err(malformed(format!(
            "invalid snapshot_id '{snapshot_id}' (expected s<hex8>)"
        )));
    }
    let pid_u64 =
        opt_u64(root, "pid")?.ok_or_else(|| malformed("snapshot has no integer 'pid'"))?;
    let pid = u32::try_from(pid_u64).map_err(|_| malformed("snapshot pid overflows u32"))?;
    let (wid_sc, window_id_num) = parse_window_id_value(root.get("window_id"))?;
    let window_id = fallback_wid
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .map_or(wid_sc, String::from);
    let app = opt_str(root, "app_name")?
        .or(fallback_app)
        .unwrap_or("")
        .to_string();
    let window_title = opt_str(root, "window_title")?
        .unwrap_or(app.as_str())
        .to_string();
    let truncated = opt_bool(root, "truncated")?.unwrap_or(false);
    let complete = opt_bool(root, "elements_complete")?.unwrap_or(!truncated);
    let elements = root
        .get("elements")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("get_window_state has no 'elements' array"))?;

    let mut elem_map: HashMap<u64, (Option<u64>, Map<String, Value>)> =
        HashMap::with_capacity(elements.len());
    let mut elem_order: Vec<u64> = Vec::with_capacity(elements.len());

    for item in elements {
        let obj = req_obj(item, "snapshot element")?;
        let index = opt_u64(obj, "element_index")?
            .ok_or_else(|| malformed("element has no integer 'element_index'"))?;
        if elem_map.contains_key(&index) {
            return Err(malformed(format!("duplicate element_index {index}")));
        }
        opt_u64(obj, "depth")?.ok_or_else(|| malformed("element has no integer 'depth'"))?;
        let parent = opt_u64(obj, "parent_index")?;
        let role = req_str(obj, "role", "element")?.trim();
        if role.is_empty() {
            return Err(malformed("element has empty 'role'"));
        }
        let mut node = Map::new();
        node.insert("role".into(), Value::String(role.to_string()));
        if let Some(tok) = opt_str(obj, "element_token")? {
            if parse_element_token(tok).is_none() {
                return Err(malformed(format!("invalid element_token '{tok}'")));
            }
            node.insert("ref_id".into(), Value::String(tok.to_string()));
        }
        if let Some(lbl) = opt_str(obj, "label")?
            .or(opt_str(obj, "title")?)
            .filter(|s| !s.is_empty())
        {
            node.insert("name".into(), Value::String(lbl.to_string()));
        }
        if let Some(val) = opt_str(obj, "value")? {
            node.insert("value".into(), Value::String(val.to_string()));
        }
        let mut states = Vec::new();
        if let Some(en) = opt_bool(obj, "enabled")? {
            states.push(Value::String(
                if en { "enabled" } else { "disabled" }.into(),
            ));
        }
        if opt_bool(obj, "selected")? == Some(true) {
            states.push(Value::String("selected".into()));
        }
        if !states.is_empty() {
            node.insert("states".into(), Value::Array(states));
        }
        if let Some(acts_val) = obj.get("actions").filter(|v| !v.is_null()) {
            let arr = acts_val
                .as_array()
                .ok_or_else(|| malformed("actions is not an array"))?;
            let mut acts = Vec::with_capacity(arr.len());
            for a in arr {
                acts.push(Value::String(
                    a.as_str()
                        .ok_or_else(|| malformed("action entry is not a string"))?
                        .into(),
                ));
            }
            if !acts.is_empty() {
                node.insert("available_actions".into(), Value::Array(acts));
            }
        }
        if let Some(frame_val) = obj.get("frame").filter(|v| !v.is_null()) {
            let b = parse_bounds_obj(frame_val)?;
            if include_bounds {
                node.insert(
                    "bounds".into(),
                    json!({"x": b.x, "y": b.y, "width": b.width, "height": b.height}),
                );
            }
        }
        elem_order.push(index);
        elem_map.insert(index, (parent, node));
    }

    let mut obs_by_parent: HashMap<Option<u64>, Vec<Value>> = HashMap::new();
    if let Some(obs_val) = root.get("observations").filter(|v| !v.is_null()) {
        let obs_arr = obs_val
            .as_array()
            .ok_or_else(|| malformed("observations field is not an array"))?;
        for item in obs_arr {
            let obj = req_obj(item, "observation")?;
            let role = req_str(obj, "role", "observation")?.trim();
            if role.is_empty() {
                return Err(malformed("observation has empty 'role'"));
            }
            opt_u64(obj, "depth")?.ok_or_else(|| malformed("observation has no 'depth'"))?;
            let parent = opt_u64(obj, "parent_index")?;
            let mut obs_node = Map::new();
            obs_node.insert("role".into(), Value::String(role.to_string()));
            if let Some(lbl) = opt_str(obj, "label")?.filter(|s| !s.is_empty()) {
                obs_node.insert("name".into(), Value::String(lbl.to_string()));
            }
            if let Some(val) = opt_str(obj, "value")? {
                obs_node.insert("value".into(), Value::String(val.to_string()));
            }
            if let Some(frame_val) = obj.get("frame").filter(|v| !v.is_null()) {
                let b = parse_bounds_obj(frame_val)?;
                if include_bounds {
                    obs_node.insert(
                        "bounds".into(),
                        json!({"x": b.x, "y": b.y, "width": b.width, "height": b.height}),
                    );
                }
            }
            if !interactive_only {
                let key = parent.filter(|p| elem_map.contains_key(p));
                obs_by_parent
                    .entry(key)
                    .or_default()
                    .push(Value::Object(obs_node));
            }
        }
    }

    let mut children_idx: HashMap<Option<u64>, Vec<u64>> = HashMap::new();
    for &idx in &elem_order {
        let parent = elem_map[&idx].0.filter(|p| elem_map.contains_key(p));
        if parent == Some(idx) {
            return Err(malformed(format!("element {idx} lists itself as parent")));
        }
        children_idx.entry(parent).or_default().push(idx);
    }

    let depth_cap = if skeleton {
        Some(1usize)
    } else {
        max_depth.map(|d| d.clamp(1, 32) as usize)
    };

    fn verify_acyclic_reachability(
        idx: u64,
        children_idx: &HashMap<Option<u64>, Vec<u64>>,
        ancestors: &mut HashSet<u64>,
        reachable: &mut HashSet<u64>,
    ) -> AppResult<()> {
        if !ancestors.insert(idx) {
            return Err(malformed(format!("cycle in element parent_index at {idx}")));
        }
        if reachable.insert(idx) {
            if let Some(kids) = children_idx.get(&Some(idx)) {
                for &cid in kids {
                    verify_acyclic_reachability(cid, children_idx, ancestors, reachable)?;
                }
            }
        }
        ancestors.remove(&idx);
        Ok(())
    }

    let (mut ancestors, mut reachable) = (HashSet::new(), HashSet::new());
    if let Some(root_ids) = children_idx.get(&None) {
        for &id in root_ids {
            verify_acyclic_reachability(id, &children_idx, &mut ancestors, &mut reachable)?;
        }
    }
    if reachable.len() != elem_map.len() {
        return Err(malformed("cyclic parent_index graph in snapshot elements"));
    }

    #[allow(clippy::too_many_arguments)]
    fn build_node(
        idx: u64,
        depth: usize,
        depth_cap: Option<usize>,
        skeleton: bool,
        elem_map: &HashMap<u64, (Option<u64>, Map<String, Value>)>,
        children_idx: &HashMap<Option<u64>, Vec<u64>>,
        obs_by_parent: &HashMap<Option<u64>, Vec<Value>>,
    ) -> Value {
        let mut node = elem_map[&idx].1.clone();
        let e_kids = children_idx.get(&Some(idx)).map_or(&[][..], Vec::as_slice);
        let o_kids = obs_by_parent.get(&Some(idx)).map_or(&[][..], Vec::as_slice);
        let total = e_kids.len() + o_kids.len();
        if depth_cap.is_some_and(|cap| depth >= cap) {
            if skeleton && total > 0 {
                node.insert("children_count".into(), Value::from(total as u64));
            }
            return Value::Object(node);
        }
        let mut kids = Vec::with_capacity(total);
        for &cid in e_kids {
            kids.push(build_node(
                cid,
                depth + 1,
                depth_cap,
                skeleton,
                elem_map,
                children_idx,
                obs_by_parent,
            ));
        }
        kids.extend(o_kids.iter().cloned());
        if !kids.is_empty() {
            node.insert("children".into(), Value::Array(kids));
        }
        Value::Object(node)
    }

    let mut root_children = Vec::new();
    if let Some(root_ids) = children_idx.get(&None) {
        for &id in root_ids {
            root_children.push(build_node(
                id,
                1,
                depth_cap,
                skeleton,
                &elem_map,
                &children_idx,
                &obs_by_parent,
            ));
        }
    }
    if let Some(root_obs) = obs_by_parent.get(&None) {
        root_children.extend(root_obs.iter().cloned());
    }

    Ok(ParsedWindowSnapshot {
        snapshot_id: snapshot_id.to_string(),
        app,
        window_id: window_id.clone(),
        pid,
        window_id_num,
        complete,
        ref_count: u32::try_from(elements.len()).unwrap_or(u32::MAX),
        tree: json!({ "role": "window", "name": window_title, "window_id": window_id, "children": root_children }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_sharing_indicator_is_filtered_before_window_validation() {
        let windows = parse_window_list(
            &json!({"windows": [
                {"kind": "window_sharing_indicator"},
                {"window_id": 7, "id": 8, "app_name": "Notes", "focused": true, "is_focused": false}
            ]}),
            false,
        )
        .unwrap();
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].info.app_name, "Notes");
        assert_eq!(windows[0].window_id_num, 7);
    }

    #[test]
    fn snapshot_dag_pruning_accepts_all_acyclic_forests_and_rejects_hidden_cycles() {
        // Exhaustively verify all parent assignments for 4 nodes where node i's parent in {None} U 0..i (all 4! = 24 valid DAGs)
        // across every (interactive_only, skeleton, max_depth) combination, plus cyclic graphs hidden below depth 1.
        for p1 in [None, Some(0u64)] {
            for p2 in [None, Some(0u64), Some(1)] {
                for p3 in [None, Some(0u64), Some(1), Some(2)] {
                    let sc = json!({
                        "snapshot_id": "s000000aa",
                        "pid": 42,
                        "window_id": 7,
                        "app_name": "Calc",
                        "elements": [
                            { "element_index": 0, "depth": 0, "role": "AXGroup", "element_token": "s000000aa:0" },
                            { "element_index": 1, "parent_index": p1, "depth": 1, "role": "AXGroup", "element_token": "s000000aa:1" },
                            { "element_index": 2, "parent_index": p2, "depth": 2, "role": "AXButton", "element_token": "s000000aa:2" },
                            { "element_index": 3, "parent_index": p3, "depth": 3, "role": "AXButton", "element_token": "s000000aa:3" }
                        ],
                        "observations": [
                            { "role": "AXStaticText", "parent_index": 0, "depth": 1, "value": "0" }
                        ]
                    });
                    for interactive in [false, true] {
                        for skeleton in [false, true] {
                            for max_depth in [None, Some(1), Some(2), Some(5)] {
                                parse_window_snapshot(
                                    &sc,
                                    None,
                                    None,
                                    interactive,
                                    skeleton,
                                    max_depth,
                                    false,
                                )
                                .expect(
                                    "valid acyclic forest must succeed under all pruning flags",
                                );
                            }
                        }
                    }
                }
            }
        }

        // Cycle hidden deeper than skeleton depth cap (nodes 2 <-> 3 under root 0) MUST still fail with CMP-068!
        let hidden_cycle = json!({
            "snapshot_id": "s000000bb",
            "pid": 42,
            "window_id": 7,
            "elements": [
                { "element_index": 0, "depth": 0, "role": "AXGroup", "element_token": "s000000bb:0" },
                { "element_index": 2, "parent_index": 3, "depth": 2, "role": "AXGroup", "element_token": "s000000bb:2" },
                { "element_index": 3, "parent_index": 2, "depth": 3, "role": "AXGroup", "element_token": "s000000bb:3" }
            ]
        });
        let err = parse_window_snapshot(&hidden_cycle, None, None, false, true, Some(1), false)
            .expect_err("cycle hidden behind skeleton depth cap must fail closed");
        assert_eq!(err.code(), "CMP-068");
    }
}

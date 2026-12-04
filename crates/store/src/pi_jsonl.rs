//! 职责：提供 `pi` v1.7.0 JSONL v3 统一编解码器与同目录临时文件 `sync_all` + `rename` 原子写入原语。
//! 边界与依赖：位于 `crates/store`，依赖 `base64`、`serde_json`、`uuid` 与 `kernel`，供 `pi_exporter`、`pi_sessions` 与 `app::pi` 统一复用。
//! 核心不变量/约束：严格 `0x0A`（LF）分帧且拒绝内嵌裸 CR/LF；所有写盘必须先写同目录随机 `.jsonl.tmp`、`sync_all` 后再 `rename`。

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use kernel::{
    AppError, AppResult, Attachment, ErrorClass, MessageRole, TokenUsage, TranscriptEvent,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::pi_sessions::{sanitize_session_segment, RawToolItem};

fn jsonl_err(msg: impl Into<String>) -> AppError {
    AppError::coded("STO-050", ErrorClass::UserFixable, msg)
}
fn str_field<'a>(map: &'a Map<String, Value>, key: &str) -> &'a str {
    map.get(key).and_then(Value::as_str).unwrap_or("")
}
fn opt_str_field(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key).and_then(Value::as_str).map(str::to_owned)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExportedMessageMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_duration_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_token_usage: Option<bool>,
}

impl ExportedMessageMeta {
    pub(crate) fn empty() -> Self {
        Self::default()
    }
}

pub(crate) enum ParsedJsonlRecord {
    Event(TranscriptEvent, ExportedMessageMeta),
    ToolStep(
        String,
        Option<String>,
        &'static str,
        Vec<RawToolItem>,
        String,
    ),
    ContextEdit(String, Option<String>, String, Option<String>, String),
    NonContext(String, Option<String>, String, String),
}

pub fn parse_image_attachment_block(att: &Attachment) -> Option<Value> {
    if att.kind != "image" {
        return None;
    }
    let (mime, b64) = att
        .data_url_or_path
        .trim()
        .strip_prefix("data:")?
        .split_once(";base64,")?;
    Some(json!({ "type": "image", "data": b64, "mimeType": mime }))
}

pub fn serialize_user_jsonl_content(
    content: &str,
    attachments: &[Attachment],
    encode_binary_fallback: bool,
) -> Value {
    if attachments.is_empty() {
        return Value::String(content.to_string());
    }
    let mut blocks = vec![json!({ "type": "text", "text": content })];
    for att in attachments {
        if let Some(img) = parse_image_attachment_block(att) {
            blocks.push(img);
        } else if let Some(text) = att.text_content() {
            blocks.push(json!({ "type": "text", "text": format!("<file name=\"{}\">\n{text}\n</file>\n", att.name) }));
        } else if encode_binary_fallback {
            let encoded = STANDARD.encode(att.data_url_or_path.as_bytes());
            blocks.push(json!({ "type": "text", "text": format!("<file name=\"{}\">{encoded}</file>\n", att.name) }));
        } else {
            blocks.push(
                json!({ "type": "text", "text": format!("<file name=\"{}\"></file>\n", att.name) }),
            );
        }
    }
    Value::Array(blocks)
}

pub fn serialize_pi_usage(usage: Option<&TokenUsage>) -> Value {
    let inp = usage.and_then(|u| u.prompt_tokens).unwrap_or(0);
    let out = usage.and_then(|u| u.completion_tokens).unwrap_or(0);
    let cache = usage.and_then(|u| u.cached_tokens).unwrap_or(0);
    let total = usage
        .and_then(|u| u.total_tokens)
        .unwrap_or(inp.saturating_add(out));
    let cost = usage.and_then(|u| u.cost_usd).unwrap_or(0.0);
    let cost_set = usage.and_then(|u| u.cost_usd).is_some();
    let mut obj = json!({
        "input": inp, "output": out, "cacheRead": cache, "cacheWrite": 0, "totalTokens": total,
        "cost": { "input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0, "total": cost, "totalFromProvider": cost_set },
    });
    if let Some(r) = usage.and_then(|u| u.reasoning_tokens) {
        obj["reasoning"] = json!(r);
    }
    obj
}

pub fn serialize_assistant_jsonl_message(
    content: Vec<Value>,
    model: &str,
    usage: Option<&TokenUsage>,
    stop: &str,
    ts_ms: i64,
) -> Value {
    json!({
        "role": "assistant", "content": content, "api": "openai-responses",
        "provider": "noexp", "model": model, "usage": serialize_pi_usage(usage),
        "stopReason": stop, "timestamp": ts_ms,
    })
}

#[allow(clippy::too_many_arguments)]
pub fn build_assistant_jsonl_entry(
    entry_id: &str,
    parent_id: Option<String>,
    content: &str,
    reasoning: Option<&str>,
    model_id: &str,
    usage: Option<&TokenUsage>,
    stop_reason: &str,
    ts_iso: &str,
    ts_ms: i64,
) -> Value {
    let mut blocks = Vec::new();
    if let Some(r) = reasoning.filter(|s| !s.is_empty()) {
        blocks.push(json!({ "type": "thinking", "thinking": r }));
    }
    blocks.push(json!({ "type": "text", "text": content }));
    json!({
        "type": "message", "id": entry_id, "parentId": parent_id, "timestamp": ts_iso,
        "message": serialize_assistant_jsonl_message(blocks, model_id, usage, stop_reason, ts_ms),
    })
}

pub fn rewrite_jsonl_tail_atomically(
    path: &Path,
    head: &[u8],
    tail_records: &[Value],
) -> AppResult<u64> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("session");
    let tmp = parent.join(format!(
        ".{}.{}.jsonl.tmp",
        sanitize_session_segment(stem),
        Uuid::new_v4().simple()
    ));
    let mut out = Vec::with_capacity(head.len() + tail_records.len() * 192);
    out.extend_from_slice(head);
    for rec in tail_records {
        let s = serde_json::to_string(rec)?;
        if s.contains('\n') || s.contains('\r') {
            return Err(AppError::coded(
                "STO-052",
                ErrorClass::Bug,
                "Serialized JSONL frame contained raw CR/LF bytes",
            ));
        }
        out.extend_from_slice(s.as_bytes());
        out.push(b'\n');
    }
    let res = File::create(&tmp).and_then(|mut f| f.write_all(&out).and_then(|()| f.sync_all()));
    if let Err(err) = res.and_then(|()| fs::rename(&tmp, path)) {
        if let Err(e) = fs::remove_file(&tmp) {
            tracing::debug!(path = %tmp.display(), error = %e, "Temporary JSONL cleanup skipped");
        }
        return Err(err.into());
    }
    Ok(out.len() as u64)
}

pub(crate) fn parse_complete_jsonl_slice(
    slice: &[u8],
    require_header: bool,
) -> AppResult<(Vec<ParsedJsonlRecord>, usize, bool)> {
    let Some(last_nl) = slice.iter().rposition(|&b| b == b'\n') else {
        return Ok((Vec::new(), 0, !slice.is_empty()));
    };
    let complete_len = last_nl + 1;
    let (mut records, mut line_start) = (Vec::new(), 0_usize);
    for (idx, &byte) in slice[..complete_len].iter().enumerate() {
        if byte == b'\n' {
            records.push(parse_jsonl_line(&slice[line_start..idx])?);
            line_start = idx + 1;
        }
    }
    if require_header
        && !matches!(
            records.first(),
            Some(ParsedJsonlRecord::Event(
                TranscriptEvent::SessionHeader { .. },
                _
            ))
        )
    {
        return Err(jsonl_err(
            "First JSONL frame of a pi v3 session must be a {\"type\":\"session\"} header",
        ));
    }
    Ok((records, complete_len, complete_len < slice.len()))
}

fn plain_msg(
    eid: String,
    pid: Option<String>,
    role: MessageRole,
    content: String,
    atts: Vec<Attachment>,
    ts: String,
    meta: ExportedMessageMeta,
) -> ParsedJsonlRecord {
    ParsedJsonlRecord::Event(
        TranscriptEvent::MessageEntry {
            entry_id: eid,
            parent_entry_id: pid,
            role,
            model: None,
            content,
            reasoning: None,
            attachments: atts,
            token_usage: None,
            created_at: ts,
        },
        meta,
    )
}

fn parse_single_jsonl_object(obj: &Value) -> AppResult<ParsedJsonlRecord> {
    let map = obj
        .as_object()
        .ok_or_else(|| jsonl_err("pi JSONL frame must be a JSON object"))?;
    let entry_type = map
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| jsonl_err("pi JSONL frame missing string 'type'"))?;

    if entry_type == "session" {
        let sid = str_field(map, "id").trim();
        if sid.is_empty() {
            return Err(jsonl_err("pi session header missing non-empty 'id'"));
        }
        let version = map.get("version").and_then(Value::as_u64).unwrap_or(1) as u32;
        if version == 0 || version > 3 {
            return Err(jsonl_err(format!(
                "Unsupported pi session version {version}"
            )));
        }
        return Ok(ParsedJsonlRecord::Event(
            TranscriptEvent::SessionHeader {
                session_id: sid.to_string(),
                version,
                cwd: opt_str_field(map, "cwd").filter(|s| !s.is_empty()),
                timestamp: str_field(map, "timestamp").to_string(),
            },
            ExportedMessageMeta::empty(),
        ));
    }

    let eid = str_field(map, "id").trim();
    if eid.is_empty() {
        return Err(jsonl_err(format!(
            "pi '{entry_type}' entry missing non-empty 'id'"
        )));
    }
    let (entry_id, pid, ts) = (
        eid.to_string(),
        opt_str_field(map, "parentId"),
        str_field(map, "timestamp").to_string(),
    );
    let meta = map
        .get("noexpMeta")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_else(ExportedMessageMeta::empty);

    match entry_type {
        "message" => parse_message_entry(map, entry_id, pid, ts, meta),
        "compaction" => Ok(ParsedJsonlRecord::Event(
            TranscriptEvent::CompactionEntry {
                entry_id,
                parent_entry_id: pid,
                first_kept_entry_id: opt_str_field(map, "firstKeptEntryId"),
                summary: str_field(map, "summary").to_string(),
                tokens_before: map
                    .get("tokensBefore")
                    .and_then(Value::as_u64)
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(0),
                created_at: ts,
            },
            ExportedMessageMeta::empty(),
        )),
        "branch_summary" => Ok(ParsedJsonlRecord::Event(
            TranscriptEvent::BranchSummaryEntry {
                entry_id,
                parent_entry_id: pid,
                from_entry_id: str_field(map, "fromId").to_string(),
                summary: str_field(map, "summary").to_string(),
                created_at: ts,
            },
            ExportedMessageMeta::empty(),
        )),
        "context_edit" => {
            let target = opt_str_field(map, "targetId")
                .ok_or_else(|| jsonl_err("pi context_edit entry missing 'targetId'"))?;
            let rep = match map.get("replacement") {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.clone()),
                Some(Value::Array(b)) => Some(extract_content_blocks(b, &entry_id).0),
                Some(other) => Some(other.to_string()),
            };
            Ok(ParsedJsonlRecord::ContextEdit(
                entry_id, pid, target, rep, ts,
            ))
        }
        "custom_message" => Ok(parse_custom_role_entry(
            map,
            entry_id,
            pid,
            ts,
            meta,
            "custom_message",
        )),
        other => Ok(ParsedJsonlRecord::NonContext(
            entry_id,
            pid,
            other.into(),
            ts,
        )),
    }
}

fn parse_message_entry(
    map: &Map<String, Value>,
    eid: String,
    pid: Option<String>,
    ts: String,
    meta: ExportedMessageMeta,
) -> AppResult<ParsedJsonlRecord> {
    let msg = map
        .get("message")
        .and_then(Value::as_object)
        .ok_or_else(|| jsonl_err("pi message entry missing 'message' object"))?;
    match str_field(msg, "role") {
        role @ ("user" | "bashExecution") => {
            let (c, _, atts) = if role == "bashExecution" {
                (
                    format!(
                        "$ {}\n{}",
                        str_field(msg, "command"),
                        str_field(msg, "output")
                    ),
                    None,
                    Vec::new(),
                )
            } else {
                extract_any_content(msg.get("content"), &eid)
            };
            Ok(plain_msg(eid, pid, MessageRole::User, c, atts, ts, meta))
        }
        "assistant" => {
            let (content, reasoning, _) = extract_any_content(msg.get("content"), &eid);
            let calls = msg
                .get("content")
                .and_then(Value::as_array)
                .map_or_else(Vec::new, |a| decode_tool_calls(a));
            if str_field(msg, "stopReason") == "toolUse"
                && !calls.is_empty()
                && meta == ExportedMessageMeta::default()
            {
                return Ok(ParsedJsonlRecord::ToolStep(
                    eid,
                    pid,
                    "assistant_tool_use",
                    calls,
                    ts,
                ));
            }
            Ok(ParsedJsonlRecord::Event(
                TranscriptEvent::MessageEntry {
                    entry_id: eid,
                    parent_entry_id: pid,
                    role: MessageRole::Assistant,
                    model: opt_str_field(msg, "model").filter(|s| !s.is_empty()),
                    content,
                    reasoning,
                    attachments: Vec::new(),
                    token_usage: msg.get("usage").and_then(decode_pi_usage),
                    created_at: ts,
                },
                meta,
            ))
        }
        "toolResult" => {
            let out = extract_any_content(msg.get("content"), &eid).0;
            Ok(ParsedJsonlRecord::ToolStep(
                eid,
                pid,
                "tool_result",
                vec![(str_field(msg, "toolCallId").to_string(), None, out)],
                ts,
            ))
        }
        "system" => {
            let is_loadout = ["sections", "toolsAdded", "toolsRemoved"]
                .iter()
                .any(|k| msg.contains_key(*k));
            let (c, _, _) = extract_any_content(msg.get("content"), &eid);
            if is_loadout || c.trim().is_empty() {
                Ok(ParsedJsonlRecord::NonContext(
                    eid,
                    pid,
                    "system_loadout".into(),
                    ts,
                ))
            } else {
                Ok(plain_msg(
                    eid,
                    pid,
                    MessageRole::System,
                    c,
                    Vec::new(),
                    ts,
                    meta,
                ))
            }
        }
        "custom" => Ok(parse_custom_role_entry(msg, eid, pid, ts, meta, "custom")),
        other => Ok(ParsedJsonlRecord::NonContext(
            eid,
            pid,
            format!("message:{other}"),
            ts,
        )),
    }
}

fn parse_custom_role_entry(
    obj: &Map<String, Value>,
    eid: String,
    pid: Option<String>,
    ts: String,
    meta: ExportedMessageMeta,
    fb: &str,
) -> ParsedJsonlRecord {
    let display = obj.get("display").and_then(Value::as_bool).unwrap_or(true);
    let (c, _, atts) = extract_any_content(obj.get("content"), &eid);
    match str_field(obj, "customType") {
        "noexp.tool" => plain_msg(eid, pid, MessageRole::Tool, c, atts, ts, meta),
        "noexp.system" => plain_msg(eid, pid, MessageRole::System, c, atts, ts, meta),
        _ if display => plain_msg(eid, pid, MessageRole::System, c, atts, ts, meta),
        _ => ParsedJsonlRecord::NonContext(eid, pid, fb.into(), ts),
    }
}

fn extract_any_content(
    val: Option<&Value>,
    eid: &str,
) -> (String, Option<String>, Vec<Attachment>) {
    match val {
        Some(Value::String(s)) => (s.clone(), None, Vec::new()),
        Some(Value::Array(b)) => extract_content_blocks(b, eid),
        _ => (String::new(), None, Vec::new()),
    }
}

fn extract_content_blocks(
    blocks: &[Value],
    eid: &str,
) -> (String, Option<String>, Vec<Attachment>) {
    let (mut texts, mut thoughts, mut atts) = (Vec::new(), Vec::new(), Vec::new());
    for (idx, b) in blocks
        .iter()
        .enumerate()
        .filter_map(|(i, v)| Some((i, v.as_object()?)))
    {
        match str_field(b, "type") {
            "text" => {
                let raw = str_field(b, "text");
                if let Some(att) = (idx > 0)
                    .then(|| decode_framed_file_block(raw, eid, idx))
                    .flatten()
                {
                    atts.push(att);
                } else {
                    texts.push(raw.to_string());
                }
            }
            "thinking" if !str_field(b, "thinking").is_empty() => {
                thoughts.push(str_field(b, "thinking").to_string())
            }
            "image" => {
                let data = str_field(b, "data");
                let mime = b
                    .get("mimeType")
                    .and_then(Value::as_str)
                    .unwrap_or("image/png");
                atts.push(Attachment {
                    id: format!("{eid}-img-{idx}"),
                    kind: "image".into(),
                    name: format!("image-{}", idx + 1),
                    mime_type: mime.into(),
                    data_url_or_path: format!("data:{mime};base64,{data}"),
                    size_bytes: STANDARD.decode(data).map(|v| v.len() as u64).unwrap_or(0),
                });
            }
            _ => {}
        }
    }
    (
        texts.join(""),
        (!thoughts.is_empty()).then(|| thoughts.join("\n\n")),
        atts,
    )
}

fn decode_framed_file_block(raw: &str, eid: &str, idx: usize) -> Option<Attachment> {
    let (name, after) = raw.strip_prefix("<file name=\"")?.split_once("\">")?;
    let body_raw = after
        .strip_suffix("</file>\n")
        .or_else(|| after.strip_suffix("</file>"))?;
    let body = body_raw
        .strip_prefix('\n')
        .and_then(|s| s.strip_suffix('\n'))
        .unwrap_or(body_raw);
    Some(Attachment {
        id: format!("{eid}-file-{idx}"),
        kind: "file".into(),
        name: name.into(),
        mime_type: "text/plain".into(),
        data_url_or_path: format!(
            "data:text/plain;base64,{}",
            STANDARD.encode(body.as_bytes())
        ),
        size_bytes: body.len() as u64,
    })
}

fn decode_tool_calls(blocks: &[Value]) -> Vec<RawToolItem> {
    blocks
        .iter()
        .filter_map(Value::as_object)
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("toolCall"))
        .map(|b| {
            let cid = str_field(b, "id").to_string();
            let name = str_field(b, "name").to_string();
            let args = b
                .get("argumentsError")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    serde_json::to_string(b.get("arguments").unwrap_or(&json!({})))
                        .unwrap_or_else(|_| "{}".into())
                });
            (cid, Some(name), args)
        })
        .collect()
}

fn decode_pi_usage(usage: &Value) -> Option<TokenUsage> {
    let obj = usage.as_object()?;
    let u32_at = |k: &str| {
        obj.get(k)
            .and_then(Value::as_u64)
            .map(|v| u32::try_from(v).unwrap_or(u32::MAX))
    };
    let (inp, out) = (u32_at("input").unwrap_or(0), u32_at("output").unwrap_or(0));
    let total = u32_at("totalTokens").unwrap_or(inp.saturating_add(out));
    let cost_obj = obj.get("cost").and_then(Value::as_object);
    let total_cost = cost_obj
        .and_then(|c| c.get("total"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let cost_set = cost_obj
        .and_then(|c| c.get("totalFromProvider"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if inp == 0 && out == 0 && total == 0 && !cost_set && total_cost == 0.0 {
        return None;
    }
    Some(TokenUsage {
        prompt_tokens: Some(inp),
        completion_tokens: Some(out),
        total_tokens: Some(total),
        cost_usd: (cost_set || total_cost > 0.0).then_some(total_cost),
        cached_tokens: u32_at("cacheRead").filter(|&c| c > 0),
        reasoning_tokens: u32_at("reasoning"),
    })
}

const TAIL_SCAN_CHUNK_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct PiJsonlTailWindow {
    pub session_id: String,
    pub events: Vec<TranscriptEvent>,
    pub next_before_entry_id: Option<String>,
    pub has_partial_tail: bool,
    pub bytes_scanned: u64,
}

fn transcript_event_id(ev: &TranscriptEvent) -> Option<&str> {
    match ev {
        TranscriptEvent::SessionHeader { .. } => None,
        TranscriptEvent::MessageEntry { entry_id, .. }
        | TranscriptEvent::CompactionEntry { entry_id, .. }
        | TranscriptEvent::BranchSummaryEntry { entry_id, .. } => Some(entry_id.as_str()),
    }
}

fn record_entry_id(rec: &ParsedJsonlRecord) -> Option<&str> {
    match rec {
        ParsedJsonlRecord::Event(ev, _) => transcript_event_id(ev),
        ParsedJsonlRecord::ToolStep(id, ..)
        | ParsedJsonlRecord::ContextEdit(id, ..)
        | ParsedJsonlRecord::NonContext(id, ..) => Some(id.as_str()),
    }
}

fn parse_jsonl_line(raw: &[u8]) -> AppResult<ParsedJsonlRecord> {
    let trimmed = raw.strip_suffix(b"\r").unwrap_or(raw);
    if trimmed.is_empty() {
        return Err(jsonl_err("Blank JSONL frame in pi session file"));
    }
    let s = std::str::from_utf8(trimmed)
        .map_err(|e| jsonl_err(format!("Invalid UTF-8 in pi JSONL frame: {e}")))?;
    let obj: Value = serde_json::from_str(s)
        .map_err(|e| jsonl_err(format!("Malformed JSON in pi JSONL frame: {e}")))?;
    parse_single_jsonl_object(&obj)
}

// integration-test-hook: tail-window JSONL reader for large session pagination (crates/store/tests/integration_cases/global_search.rs)
pub fn read_pi_jsonl_tail_window(
    path: &Path,
    limit: usize,
    before_entry_id: Option<&str>,
) -> AppResult<PiJsonlTailWindow> {
    let mut file = File::open(path)?;
    let file_len = file.metadata()?.len();
    let mut hdr_buf = Vec::with_capacity(256);
    {
        let mut reader = BufReader::new(&mut file);
        let n = reader.read_until(b'\n', &mut hdr_buf)?;
        if n == 0 || hdr_buf.last() != Some(&b'\n') {
            return Err(jsonl_err(
                "First JSONL frame of a pi v3 session must be a complete {\"type\":\"session\"} header",
            ));
        }
    }
    let header_end = hdr_buf.len() as u64;
    let session_id = match parse_jsonl_line(&hdr_buf[..hdr_buf.len() - 1])? {
        ParsedJsonlRecord::Event(TranscriptEvent::SessionHeader { session_id, .. }, _) => {
            session_id
        }
        _ => {
            return Err(jsonl_err(
                "First JSONL frame of a pi v3 session must be a {\"type\":\"session\"} header",
            ))
        }
    };

    let anchor = before_entry_id.map(str::trim).filter(|s| !s.is_empty());
    if limit == 0 && anchor.is_none() {
        return Ok(PiJsonlTailWindow {
            session_id,
            events: Vec::new(),
            next_before_entry_id: None,
            has_partial_tail: false,
            bytes_scanned: header_end,
        });
    }

    let (mut pos, mut bytes_scanned) = (file_len, header_end);
    let (mut seen_final_nl, mut has_partial_tail) = (false, false);
    let (mut waiting_anchor, mut has_older_event) = (anchor.is_some(), false);
    let (mut carry, mut rev_events) = (
        Vec::<u8>::new(),
        Vec::<TranscriptEvent>::with_capacity(limit.min(256)),
    );

    let mut visit_line = |line: &[u8]| -> AppResult<bool> {
        let rec = parse_jsonl_line(line)?;
        if waiting_anchor {
            if record_entry_id(&rec) == anchor {
                waiting_anchor = false;
                if limit == 0 {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        if let ParsedJsonlRecord::Event(ev, _) = rec {
            if transcript_event_id(&ev).is_some() {
                if rev_events.len() < limit {
                    rev_events.push(ev);
                } else {
                    has_older_event = true;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    };

    'chunks: while pos > header_end {
        let read_start = pos.saturating_sub(TAIL_SCAN_CHUNK_BYTES).max(header_end);
        let read_len = (pos - read_start) as usize;
        file.seek(SeekFrom::Start(read_start))?;
        let mut chunk = vec![0_u8; read_len];
        file.read_exact(&mut chunk)?;
        bytes_scanned = bytes_scanned.saturating_add(read_len as u64);
        pos = read_start;
        if !carry.is_empty() {
            chunk.extend_from_slice(&carry);
            carry.clear();
        }
        if !seen_final_nl {
            match chunk.iter().rposition(|&b| b == b'\n') {
                Some(last_nl) => {
                    has_partial_tail = last_nl + 1 < chunk.len();
                    chunk.truncate(last_nl);
                    seen_final_nl = true;
                }
                None if pos == header_end => {
                    has_partial_tail = !chunk.is_empty();
                    break;
                }
                None => {
                    carry = chunk;
                    continue;
                }
            }
        }
        while let Some(nl) = chunk.iter().rposition(|&b| b == b'\n') {
            if visit_line(&chunk[nl + 1..])? {
                break 'chunks;
            }
            chunk.truncate(nl);
        }
        if pos == header_end {
            if !chunk.is_empty() && visit_line(&chunk)? {
                break 'chunks;
            }
        } else {
            carry = chunk;
        }
    }

    if waiting_anchor {
        return Err(AppError::NotFound(format!(
            "Entry '{}' not found in pi session '{}'",
            anchor.unwrap_or(""),
            path.display()
        )));
    }
    rev_events.reverse();
    let next_before_entry_id = has_older_event
        .then(|| {
            rev_events
                .first()
                .and_then(transcript_event_id)
                .map(str::to_owned)
        })
        .flatten();
    Ok(PiJsonlTailWindow {
        session_id,
        events: rev_events,
        next_before_entry_id,
        has_partial_tail,
        bytes_scanned,
    })
}

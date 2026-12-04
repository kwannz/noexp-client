//! 职责：实现 SQLite 历史对话树（含多分支、`run_items`、附件、`muted_from_context` 与 side-chat 父链路）到规范 `pi` v1.7.0 JSONL v3 的幂等原子导出与解析。
//! 边界与依赖：位于 `crates/store`，依赖 `base64`、`chrono`、`serde_json`、`uuid` 与同层 `pi_sessions`，供上层迁移与投影重建复用。
//! 核心不变量/约束：导出路径锁定隔离叶子目录 `sessions/<segment>/session.jsonl`；严格 `0x0A`（LF）分帧且忽略 `U+2028`/`U+2029`；同目录临时文件 `sync_all` + `rename` 原子落盘。

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::DateTime;
use kernel::{
    AppError, AppResult, Attachment, CompactionSegment, Conversation, ErrorClass, MessageNode,
    MessageRole, RunItem, RunItemRecord, SessionProjectionCursor, TokenUsage, TranscriptEvent,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::pi_sessions::{
    conversation_session_jsonl_path, decode_framed_file_block, decode_pi_usage, decode_tool_calls,
    write_projection_cursor, RawToolItem,
};
use crate::repo::now_iso;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const PI_SESSION_VERSION: u32 = 3;
type RawEntryRow = (String, Option<String>, Option<String>, &'static str, String);

fn jsonl_err(msg: impl Into<String>) -> AppError {
    AppError::coded("STO-050", ErrorClass::UserFixable, msg)
}

fn str_field<'a>(map: &'a Map<String, Value>, key: &str) -> &'a str {
    map.get(key).and_then(Value::as_str).unwrap_or("")
}

fn opt_str_field(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key).and_then(Value::as_str).map(str::to_owned)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyExportStatus {
    Exported,
    SkippedAlreadyExported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyExportOutcome {
    pub conversation_id: String,
    pub session_id: String,
    pub jsonl_path: PathBuf,
    pub byte_len: u64,
    pub exported_node_count: usize,
    pub status: LegacyExportStatus,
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

struct JsonlOut {
    lines: Vec<Value>,
    entries: Vec<RawEntryRow>,
}

impl JsonlOut {
    fn new(header: Value) -> Self {
        Self {
            lines: vec![header],
            entries: Vec::new(),
        }
    }
    fn push(
        &mut self,
        mut body: Value,
        id: String,
        pid: Option<String>,
        kind: &'static str,
        mid: Option<String>,
        ts: &str,
    ) -> String {
        let obj = body.as_object_mut().expect("entry object");
        obj.insert("id".into(), Value::String(id.clone()));
        obj.insert(
            "parentId".into(),
            pid.clone().map_or(Value::Null, Value::String),
        );
        obj.insert("timestamp".into(), Value::String(ts.to_string()));
        self.lines.push(body);
        self.entries
            .push((id.clone(), pid, mid, kind, ts.to_string()));
        id
    }
    fn aux(
        &mut self,
        body: Value,
        id: String,
        pid: Option<String>,
        kind: &'static str,
        ts: &str,
    ) -> String {
        self.push(body, id, pid, kind, None, ts)
    }
    fn finish(self) -> AppResult<(Vec<u8>, Vec<RawEntryRow>)> {
        let mut out = Vec::with_capacity(self.lines.len() * 160);
        for line in &self.lines {
            let s = serde_json::to_string(line)?;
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
        Ok((out, self.entries))
    }
}

impl SqliteStore {
    pub fn export_legacy_conversation_to_jsonl_v3(
        &self,
        conv_id: &str,
        session_dir: &Path,
        force: bool,
    ) -> AppResult<LegacyExportOutcome> {
        let conv = self.get_conversation(conv_id)?;
        let all_nodes = self.get_conversation_nodes(conv_id)?;
        if !force {
            if let Some(out) = self.check_existing_export(conv_id, session_dir, all_nodes.len())? {
                return Ok(out);
            }
        }

        let sid = self
            .pi_session(conv_id)?
            .map(|l| l.session_id)
            .unwrap_or_else(|| conv.id.clone());
        let jsonl_path = conversation_session_jsonl_path(session_dir, conv_id);
        let leaf_dir = jsonl_path.parent().unwrap_or(session_dir);
        fs::create_dir_all(leaf_dir)?;

        let parent_session = conv.parent_conversation_id.as_ref().map(|pid| {
            self.pi_session(pid)
                .ok()
                .flatten()
                .map(|l| l.file)
                .unwrap_or_else(|| {
                    conversation_session_jsonl_path(session_dir, pid)
                        .to_string_lossy()
                        .into_owned()
                })
        });

        let node_ids: Vec<&str> = all_nodes.iter().map(|n| n.id.as_str()).collect();
        let mut run_items = self.run_items(&node_ids)?;
        let compactions = self.list_compaction_segments(conv_id)?;
        let active_path = self.get_active_path_nodes(conv_id)?;

        let (bytes, emitted) = build_conversation_jsonl_v3(
            &conv,
            &sid,
            parent_session.as_deref(),
            &all_nodes,
            &active_path,
            &mut run_items,
            &compactions,
        )?;
        atomic_write_jsonl(leaf_dir, &sid, &jsonl_path, &bytes)?;
        let (path_str, byte_len) = (
            jsonl_path.to_string_lossy().into_owned(),
            bytes.len() as u64,
        );
        let last_entry_id = emitted.last().map(|m| m.0.clone());

        self.with_session_tx(conv_id, &sid, |ctx| {
            ctx.tx.execute("UPDATE conversations SET pi_session_file = ?2, pi_session_id = ?3 WHERE id = ?1", params![conv_id, &path_str, &sid]).db()?;
            ctx.tx.execute("DELETE FROM pi_entries WHERE conversation_id = ?1 AND session_id = ?2", params![conv_id, &sid]).db()?;
            for (eid, pid, mid, kind, ts) in &emitted {
                let cid = (*kind == "compaction").then_some(eid.as_str());
                ctx.put_entry(eid, pid.as_deref(), kind, mid.as_deref(), cid, None, ts)?;
            }
            write_projection_cursor(
                ctx.tx,
                &SessionProjectionCursor {
                    session_id: sid.clone(),
                    conversation_id: conv_id.to_string(),
                    jsonl_path: path_str.clone(),
                    indexed_byte_offset: byte_len,
                    last_entry_id,
                    updated_at: now_iso(),
                },
            )?;
            Ok(())
        })?;

        Ok(LegacyExportOutcome {
            conversation_id: conv_id.to_string(),
            session_id: sid,
            jsonl_path,
            byte_len,
            exported_node_count: all_nodes.len(),
            status: LegacyExportStatus::Exported,
        })
    }

    // integration-test-hook: crates/store/tests/pi_sessions_migration.rs verifies batch topological legacy export.
    pub fn export_all_legacy_conversations_to_jsonl_v3(
        &self,
        session_dir: &Path,
        force: bool,
    ) -> AppResult<Vec<LegacyExportOutcome>> {
        fs::create_dir_all(session_dir)?;
        order_parents_first(self.list_conversations(None)?)
            .into_iter()
            .map(|c| self.export_legacy_conversation_to_jsonl_v3(&c.id, session_dir, force))
            .collect()
    }

    fn check_existing_export(
        &self,
        conv_id: &str,
        session_dir: &Path,
        node_count: usize,
    ) -> AppResult<Option<LegacyExportOutcome>> {
        let Some(link) = self.pi_session(conv_id)? else {
            return Ok(None);
        };
        let path = PathBuf::from(&link.file);
        if path.parent() == Some(session_dir) {
            return Ok(None);
        }
        let Ok(m) = fs::metadata(&path) else {
            return Ok(None);
        };
        if !m.is_file() || m.len() == 0 || self.get_projection_cursor(&link.session_id)?.is_none() {
            return Ok(None);
        }
        Ok(Some(LegacyExportOutcome {
            conversation_id: conv_id.to_string(),
            session_id: link.session_id,
            jsonl_path: path,
            byte_len: m.len(),
            exported_node_count: node_count,
            status: LegacyExportStatus::SkippedAlreadyExported,
        }))
    }
}

fn order_parents_first(mut convs: Vec<Conversation>) -> Vec<Conversation> {
    convs.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    let by_id: HashMap<String, Conversation> =
        convs.iter().map(|c| (c.id.clone(), c.clone())).collect();
    let (mut seen, mut out) = (HashSet::new(), Vec::with_capacity(convs.len()));
    fn visit(
        id: &str,
        by_id: &HashMap<String, Conversation>,
        seen: &mut HashSet<String>,
        out: &mut Vec<Conversation>,
    ) {
        if !seen.insert(id.to_string()) {
            return;
        }
        let Some(c) = by_id.get(id) else { return };
        if let Some(pid) = c.parent_conversation_id.as_deref() {
            visit(pid, by_id, seen, out);
        }
        out.push(c.clone());
    }
    for c in &convs {
        visit(&c.id, &by_id, &mut seen, &mut out);
    }
    out
}

fn atomic_write_jsonl(leaf_dir: &Path, sid: &str, target: &Path, bytes: &[u8]) -> AppResult<()> {
    let tmp = leaf_dir.join(format!(
        ".{}.{}.jsonl.tmp",
        crate::pi_sessions::sanitize_session_segment(sid),
        Uuid::new_v4()
    ));
    let res = File::create(&tmp).and_then(|mut f| f.write_all(bytes).and_then(|()| f.sync_all()));
    if let Err(err) = res.and_then(|()| fs::rename(&tmp, target)) {
        if let Err(e) = fs::remove_file(&tmp) {
            tracing::debug!(path = %tmp.display(), error = %e, "Temporary JSONL cleanup skipped");
        }
        return Err(err.into());
    }
    Ok(())
}

fn build_conversation_jsonl_v3(
    conv: &Conversation,
    sid: &str,
    parent_session: Option<&str>,
    all_nodes: &[MessageNode],
    active_path: &[MessageNode],
    run_items: &mut HashMap<String, Vec<RunItemRecord>>,
    compactions: &[CompactionSegment],
) -> AppResult<(Vec<u8>, Vec<RawEntryRow>)> {
    let cwd = conv
        .worktree_path
        .as_deref()
        .or(conv.workspace_root.as_deref())
        .unwrap_or("");
    let mut header = json!({"type": "session", "version": PI_SESSION_VERSION, "id": sid, "timestamp": conv.created_at, "cwd": cwd});
    if let Some(p) = parent_session {
        header["parentSession"] = Value::String(p.to_string());
    }

    let mut out = JsonlOut::new(header);
    let node_map: HashMap<&str, &MessageNode> =
        all_nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut tail_by_node: HashMap<String, String> = HashMap::new();

    for node in topological_tree_order(conv, all_nodes, &node_map) {
        let parent_tail = node
            .parent_id
            .as_deref()
            .and_then(|pid| tail_by_node.get(pid).cloned());
        let records = run_items.remove(&node.id).unwrap_or_else(Vec::new);
        tail_by_node.insert(
            node.id.clone(),
            emit_node_entries(conv, node, parent_tail, &records, &mut out),
        );
    }

    let mut leaf = active_path
        .last()
        .and_then(|n| tail_by_node.get(&n.id).cloned());
    for seg in compactions.iter().filter(|s| !s.restored) {
        let on_active = active_path.iter().position(|n| n.id == seg.end_message_id);
        let kept_id = on_active
            .and_then(|pos| active_path.get(pos + 1).map(|n| n.id.clone()))
            .or_else(|| {
                node_map.get(seg.end_message_id.as_str()).and_then(|n| {
                    n.active_child_id
                        .clone()
                        .or_else(|| n.children_ids.first().cloned())
                })
            })
            .unwrap_or_else(|| seg.id.clone());
        let body = json!({"type": "compaction", "summary": seg.summary_text, "firstKeptEntryId": kept_id, "tokensBefore": seg.original_tokens});
        if on_active.is_some() {
            let anchor = leaf
                .take()
                .or_else(|| tail_by_node.get(&seg.end_message_id).cloned());
            leaf = Some(out.aux(body, seg.id.clone(), anchor, "compaction", &seg.created_at));
        } else {
            let _inactive = out.aux(
                body,
                seg.id.clone(),
                tail_by_node.get(&seg.end_message_id).cloned(),
                "compaction",
                &seg.created_at,
            );
        }
    }

    let info_tail = out.aux(
        json!({"type": "session_info", "name": conv.title}),
        format!("{sid}-info"),
        leaf,
        "session_info",
        &conv.updated_at,
    );
    if conv.parent_conversation_id.is_some()
        || conv.fork_message_id.is_some()
        || conv.context_end_message_id.is_some()
    {
        let data = json!({"parentConversationId": conv.parent_conversation_id, "forkMessageId": conv.fork_message_id, "contextEndMessageId": conv.context_end_message_id, "workspaceOwnerId": conv.workspace_owner_id});
        out.aux(
            json!({"type": "custom", "customType": "noexp.side_chat", "data": data}),
            format!("{sid}-sidechat"),
            Some(info_tail),
            "custom",
            &conv.created_at,
        );
    }
    out.finish()
}

fn topological_tree_order<'a>(
    conv: &'a Conversation,
    all_nodes: &'a [MessageNode],
    map: &HashMap<&'a str, &'a MessageNode>,
) -> Vec<&'a MessageNode> {
    let mut by_parent: HashMap<&'a str, Vec<&'a str>> = HashMap::new();
    let mut roots: Vec<&'a str> = conv
        .root_message_id
        .as_deref()
        .filter(|id| map.contains_key(id))
        .into_iter()
        .collect();
    for n in all_nodes {
        match n.parent_id.as_deref().filter(|pid| map.contains_key(pid)) {
            Some(pid) => by_parent.entry(pid).or_default().push(n.id.as_str()),
            None if !roots.contains(&n.id.as_str()) => roots.push(n.id.as_str()),
            None => {}
        }
    }
    let (mut seen, mut ordered) = (HashSet::new(), Vec::with_capacity(all_nodes.len()));
    let mut stack: Vec<&'a str> = all_nodes
        .iter()
        .rev()
        .map(|n| n.id.as_str())
        .chain(roots.into_iter().rev())
        .collect();
    while let Some(id) = stack.pop() {
        if seen.insert(id) {
            if let Some(&node) = map.get(id) {
                ordered.push(node);
                let kids = node
                    .children_ids
                    .iter()
                    .filter_map(|c| map.get_key_value(c.as_str()).map(|(&k, _)| k));
                let ex = by_parent.get(id).into_iter().flatten().copied();
                stack.extend(kids.chain(ex).collect::<Vec<_>>().into_iter().rev());
            }
        }
    }
    ordered
}

fn emit_node_entries(
    conv: &Conversation,
    node: &MessageNode,
    mut tail: Option<String>,
    records: &[RunItemRecord],
    out: &mut JsonlOut,
) -> String {
    let (ts_ms, ts) = (timestamp_millis(&node.created_at), node.created_at.as_str());
    let mut targets = Vec::new();
    let meta = ExportedMessageMeta {
        bot_id: node.bot_id.clone(),
        reasoning_duration_ms: node.reasoning_duration_ms,
        attachments: node.attachments.clone(),
        has_token_usage: (node.role == MessageRole::Assistant)
            .then_some(node.token_usage.is_some()),
    };

    let mut body = match node.role {
        MessageRole::User => {
            json!({"type": "message", "message": {"role": "user", "content": serialize_user_content(node), "timestamp": ts_ms}})
        }
        MessageRole::Assistant => {
            let model = node.model.as_deref().unwrap_or(&conv.active_model);
            tail = emit_assistant_run_items(node, model, ts_ms, tail, records, &mut targets, out);
            let mut content = Vec::new();
            if let Some(thinking) = node.reasoning.as_deref().filter(|r| !r.is_empty()) {
                content.push(json!({"type": "thinking", "thinking": thinking}));
            }
            if !node.content.is_empty() || content.is_empty() {
                content.push(json!({"type": "text", "text": node.content}));
            }
            json!({"type": "message", "message": serialize_assistant_message(content, model, node.token_usage.as_ref(), "stop", ts_ms)})
        }
        MessageRole::System | MessageRole::Tool => {
            let ct = if node.role == MessageRole::Tool {
                "noexp.tool"
            } else {
                "noexp.system"
            };
            json!({"type": "custom_message", "customType": ct, "content": serialize_user_content(node), "display": true})
        }
    };
    if meta != ExportedMessageMeta::default() {
        body["noexpMeta"] = serde_json::to_value(&meta).unwrap_or(Value::Null);
    }
    let mut cur = out.push(
        body,
        node.id.clone(),
        tail,
        "message",
        Some(node.id.clone()),
        ts,
    );
    targets.push(cur.clone());

    if node.muted_from_context {
        for t in targets {
            cur = out.aux(
                json!({"type": "context_edit", "targetId": t, "replacement": Value::Null}),
                format!("{t}-muted"),
                Some(cur),
                "context_edit",
                ts,
            );
        }
    }
    cur
}

fn emit_assistant_run_items(
    node: &MessageNode,
    model: &str,
    ts_ms: i64,
    mut tail: Option<String>,
    records: &[RunItemRecord],
    targets: &mut Vec<String>,
    out: &mut JsonlOut,
) -> Option<String> {
    let (mut call_names, ts) = (HashMap::new(), node.created_at.as_str());
    for batch in records.chunk_by(|a, b| a.turn == b.turn) {
        let turn = batch[0].turn;
        let mut blocks = Vec::new();
        for rec in batch {
            if let RunItem::FunctionCall {
                call_id,
                name,
                arguments,
            } = &rec.item
            {
                call_names.insert(call_id.clone(), name.clone());
                blocks.push(match serde_json::from_str::<Value>(arguments) {
                    Ok(Value::Object(a)) => json!({"type": "toolCall", "id": call_id, "name": name, "arguments": a}),
                    _ => json!({"type": "toolCall", "id": call_id, "name": name, "arguments": {}, "argumentsError": arguments}),
                });
            }
        }
        if !blocks.is_empty() {
            let body = json!({"type": "message", "message": serialize_assistant_message(blocks, model, None, "toolUse", ts_ms)});
            let tid = out.aux(
                body,
                format!("{}-t{turn}", node.id),
                tail,
                "assistant_tool_use",
                ts,
            );
            targets.push(tid.clone());
            tail = Some(tid);
        }
        for rec in batch {
            if let RunItem::FunctionCallOutput { call_id, output } = &rec.item {
                let tname = call_names.get(call_id).map_or("", String::as_str);
                let body = json!({"type": "message", "message": {"role": "toolResult", "toolCallId": call_id, "toolName": tname, "content": [{"type": "text", "text": output}], "isError": false, "timestamp": ts_ms}});
                let rid = out.aux(
                    body,
                    format!("{}-r{call_id}", node.id),
                    tail,
                    "tool_result",
                    ts,
                );
                targets.push(rid.clone());
                tail = Some(rid);
            }
        }
    }
    tail
}

fn serialize_user_content(node: &MessageNode) -> Value {
    if node.attachments.is_empty() {
        return Value::String(node.content.clone());
    }
    let mut blocks = vec![json!({"type": "text", "text": node.content})];
    for att in &node.attachments {
        let img = (att.kind == "image")
            .then(|| {
                att.data_url_or_path
                    .trim()
                    .strip_prefix("data:")?
                    .split_once(";base64,")
            })
            .flatten();
        blocks.push(match (img, att.text_content()) {
            (Some((mime, data)), _) => json!({"type": "image", "data": data, "mimeType": mime}),
            (None, Some(text)) => json!({"type": "text", "text": format!("<file name=\"{}\">\n{text}\n</file>\n", att.name)}),
            (None, None) => json!({"type": "text", "text": format!("<file name=\"{}\"></file>\n", att.name)}),
        });
    }
    Value::Array(blocks)
}

fn serialize_assistant_message(
    content: Vec<Value>,
    model: &str,
    usage: Option<&TokenUsage>,
    stop: &str,
    ts_ms: i64,
) -> Value {
    let inp = usage.and_then(|u| u.prompt_tokens).unwrap_or(0);
    let out = usage.and_then(|u| u.completion_tokens).unwrap_or(0);
    let cache = usage.and_then(|u| u.cached_tokens).unwrap_or(0);
    let total = usage
        .and_then(|u| u.total_tokens)
        .unwrap_or(inp.saturating_add(out));
    let cost = usage.and_then(|u| u.cost_usd).unwrap_or(0.0);
    let cost_set = usage.and_then(|u| u.cost_usd).is_some();
    let mut usage_obj = json!({
        "input": inp, "output": out, "cacheRead": cache, "cacheWrite": 0, "totalTokens": total,
        "cost": {"input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0, "total": cost, "totalFromProvider": cost_set},
    });
    if let Some(r) = usage.and_then(|u| u.reasoning_tokens) {
        usage_obj["reasoning"] = json!(r);
    }
    json!({"role": "assistant", "content": content, "api": "openai-responses", "provider": "noexp", "model": model, "usage": usage_obj, "stopReason": stop, "timestamp": ts_ms})
}

fn timestamp_millis(ts: &str) -> i64 {
    DateTime::parse_from_rfc3339(ts).map_or(0, |dt| dt.timestamp_millis())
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
        if byte != b'\n' {
            continue;
        }
        let mut raw = &slice[line_start..idx];
        line_start = idx + 1;
        if raw.last() == Some(&b'\r') {
            raw = &raw[..raw.len() - 1];
        }
        if raw.is_empty() {
            return Err(jsonl_err("Blank JSONL frame in pi session file"));
        }
        let s = std::str::from_utf8(raw)
            .map_err(|e| jsonl_err(format!("Invalid UTF-8 in pi JSONL frame: {e}")))?;
        let obj: Value = serde_json::from_str(s)
            .map_err(|e| jsonl_err(format!("Malformed JSON in pi JSONL frame: {e}")))?;
        records.push(parse_single_jsonl_object(&obj)?);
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
        let hdr = TranscriptEvent::SessionHeader {
            session_id: sid.to_string(),
            version,
            cwd: opt_str_field(map, "cwd").filter(|s| !s.is_empty()),
            timestamp: str_field(map, "timestamp").to_string(),
        };
        return Ok(ParsedJsonlRecord::Event(hdr, ExportedMessageMeta::empty()));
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
        "compaction" => {
            let tb = map
                .get("tokensBefore")
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(0);
            let ev = TranscriptEvent::CompactionEntry {
                entry_id,
                parent_entry_id: pid,
                first_kept_entry_id: opt_str_field(map, "firstKeptEntryId"),
                summary: str_field(map, "summary").to_string(),
                tokens_before: tb,
                created_at: ts,
            };
            Ok(ParsedJsonlRecord::Event(ev, ExportedMessageMeta::empty()))
        }
        "branch_summary" => {
            let ev = TranscriptEvent::BranchSummaryEntry {
                entry_id,
                parent_entry_id: pid,
                from_entry_id: str_field(map, "fromId").to_string(),
                summary: str_field(map, "summary").to_string(),
                created_at: ts,
            };
            Ok(ParsedJsonlRecord::Event(ev, ExportedMessageMeta::empty()))
        }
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
            let stop = str_field(msg, "stopReason");
            let model = opt_str_field(msg, "model").filter(|s| !s.is_empty());
            let (content, reasoning, _) = extract_any_content(msg.get("content"), &eid);
            let calls = msg
                .get("content")
                .and_then(Value::as_array)
                .map_or_else(Vec::new, |a| decode_tool_calls(a));
            if stop == "toolUse" && !calls.is_empty() && meta == ExportedMessageMeta::default() {
                return Ok(ParsedJsonlRecord::ToolStep(
                    eid,
                    pid,
                    "assistant_tool_use",
                    calls,
                    ts,
                ));
            }
            let ev = TranscriptEvent::MessageEntry {
                entry_id: eid,
                parent_entry_id: pid,
                role: MessageRole::Assistant,
                model,
                content,
                reasoning,
                attachments: Vec::new(),
                token_usage: msg.get("usage").and_then(decode_pi_usage),
                created_at: ts,
            };
            Ok(ParsedJsonlRecord::Event(ev, meta))
        }
        "toolResult" => {
            let out = extract_any_content(msg.get("content"), &eid).0;
            let items = vec![(str_field(msg, "toolCallId").to_string(), None, out)];
            Ok(ParsedJsonlRecord::ToolStep(
                eid,
                pid,
                "tool_result",
                items,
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
                let (data, mime) = (
                    str_field(b, "data"),
                    b.get("mimeType")
                        .and_then(Value::as_str)
                        .unwrap_or("image/png"),
                );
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

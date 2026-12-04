//! 职责：实现 SQLite 历史对话树（含多分支、`run_items`、附件、`muted_from_context` 与 side-chat 父链路）到规范 `pi` JSONL v3 的幂等原子导出。
//! 边界与依赖：位于 `crates/store`，复用 `pi_jsonl` 编解码器与 `pi_sessions` 路径/游标接口。
//! 核心不变量/约束：导出路径锁定隔离叶子目录 `sessions/<segment>/session.jsonl`；同目录临时文件 `sync_all` + `rename` 原子落盘。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::DateTime;
use kernel::{
    AppResult, CompactionSegment, Conversation, MessageNode, MessageRole, RunItem, RunItemRecord,
    SessionProjectionCursor,
};
use rusqlite::params;
use serde_json::{json, Value};

use crate::pi_jsonl::ExportedMessageMeta;
pub use crate::pi_jsonl::{
    build_assistant_jsonl_entry, parse_image_attachment_block, rewrite_jsonl_tail_atomically,
    serialize_assistant_jsonl_message, serialize_pi_usage, serialize_user_jsonl_content,
};
use crate::pi_sessions::{conversation_session_jsonl_path, write_projection_cursor};
use crate::repo::now_iso;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const PI_SESSION_VERSION: u32 = 3;
type RawEntryRow = (String, Option<String>, Option<String>, &'static str, String);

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

        let out = build_conversation_jsonl_v3(
            &conv,
            &sid,
            parent_session.as_deref(),
            &all_nodes,
            &active_path,
            &mut run_items,
            &compactions,
        );
        let byte_len = rewrite_jsonl_tail_atomically(&jsonl_path, &[], &out.lines)?;
        let path_str = jsonl_path.to_string_lossy().into_owned();
        let last_entry_id = out.entries.last().map(|m| m.0.clone());

        self.with_session_tx(conv_id, &sid, |ctx| {
            ctx.tx
                .execute(
                    "UPDATE conversations SET pi_session_file = ?2, pi_session_id = ?3 WHERE id = ?1",
                    params![conv_id, &path_str, &sid],
                )
                .db()?;
            ctx.tx
                .execute(
                    "DELETE FROM pi_entries WHERE conversation_id = ?1 AND session_id = ?2",
                    params![conv_id, &sid],
                )
                .db()?;
            for (eid, pid, mid, kind, ts) in &out.entries {
                ctx.put_entry(
                    eid,
                    pid.as_deref(),
                    kind,
                    mid.as_deref(),
                    (*kind == "compaction").then_some(eid.as_str()),
                    None,
                    ts,
                )?;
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
        let Ok(m) = fs::metadata(&path) else {
            return Ok(None);
        };
        if path.parent() == Some(session_dir)
            || !m.is_file()
            || m.len() == 0
            || self.get_projection_cursor(&link.session_id)?.is_none()
        {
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
        if seen.insert(id.to_string()) {
            if let Some(c) = by_id.get(id) {
                if let Some(pid) = c.parent_conversation_id.as_deref() {
                    visit(pid, by_id, seen, out);
                }
                out.push(c.clone());
            }
        }
    }
    for c in &convs {
        visit(&c.id, &by_id, &mut seen, &mut out);
    }
    out
}

fn build_conversation_jsonl_v3(
    conv: &Conversation,
    sid: &str,
    parent_session: Option<&str>,
    all_nodes: &[MessageNode],
    active_path: &[MessageNode],
    run_items: &mut HashMap<String, Vec<RunItemRecord>>,
    compactions: &[CompactionSegment],
) -> JsonlOut {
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
    let mut tail_by_node = HashMap::new();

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
    out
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
    let ts_ms =
        DateTime::parse_from_rfc3339(&node.created_at).map_or(0, |dt| dt.timestamp_millis());
    let ts = node.created_at.as_str();
    let mut targets = Vec::new();
    let meta = ExportedMessageMeta {
        bot_id: node.bot_id.clone(),
        reasoning_duration_ms: node.reasoning_duration_ms,
        attachments: node.attachments.clone(),
        has_token_usage: (node.role == MessageRole::Assistant)
            .then_some(node.token_usage.is_some()),
    };
    let user_content = || serialize_user_jsonl_content(&node.content, &node.attachments, false);
    let mut body = match node.role {
        MessageRole::User => {
            json!({"type": "message", "message": {"role": "user", "content": user_content(), "timestamp": ts_ms}})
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
            json!({"type": "message", "message": serialize_assistant_jsonl_message(content, model, node.token_usage.as_ref(), "stop", ts_ms)})
        }
        MessageRole::System | MessageRole::Tool => {
            let ct = if node.role == MessageRole::Tool {
                "noexp.tool"
            } else {
                "noexp.system"
            };
            json!({"type": "custom_message", "customType": ct, "content": user_content(), "display": true})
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
            let body = json!({"type": "message", "message": serialize_assistant_jsonl_message(blocks, model, None, "toolUse", ts_ms)});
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

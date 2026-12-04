//! 职责：管理 Tier-1 `pi` JSONL v3 会话增量投影、存量对话幂等迁移与单回合 `(user_message_id, assistant_message_id)` 原子对齐。
//! 边界与依赖：位于 `crates/app/src/pi`，调用 `store::SqliteStore` 的 `pi_sessions`/`pi_exporter` 接口，绝不在终态事件之后写盘。
//! 核心不变量/约束：严格遵守 `flush-before-terminal`；首字节前失败不残留空助手节点；流中途错误或取消完整保留已接收部分文本并同步推进 `SessionProjectionCursor`。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use chrono::Utc;
use kernel::pi::{SessionProjectionCursor, TranscriptEvent};
use kernel::{AppResult, Attachment, Conversation, MessageNode, MessageRole, TokenUsage};
use serde_json::{json, Value};
use store::{LegacyExportOutcome, ProjectionBatchReport, SqliteStore};

use super::config::PiRuntimePaths;
use super::side_chat::{
    ancestors_through_node, compile_side_reference, format_attachment_index,
    inherited_reference_ids, persist_tail_run_items, split_side_chat_chain, SideReferenceBundle,
};

/// Prepared session state before launching or reusing a pooled `pi` process.
#[derive(Debug, Clone)]
pub struct PreparedPiSession {
    pub session_id: String,
    pub jsonl_path: PathBuf,
    pub offset_before_turn: u64,
    pub reloaded_from_sqlite: bool,
    pub isolated_branch_file: bool,
    pub side_reference: Option<SideReferenceBundle>,
}

/// Migrates any unexported legacy conversations on startup (`export_all_legacy_conversations_to_jsonl_v3`).
pub fn migrate_legacy_conversations_on_startup(
    store: &SqliteStore,
    paths: &PiRuntimePaths,
) -> AppResult<Vec<LegacyExportOutcome>> {
    paths.ensure_dirs()?;
    store.export_all_legacy_conversations_to_jsonl_v3(&paths.sessions_dir, false)
}

fn parse_image_block(att: &Attachment) -> Option<Value> {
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

/// Formats prompt text + `<untrusted_attachment>` index (`CREAO-02`) and `pi` `ImageContent` array.
pub fn encode_prompt_and_attachments(
    content: &str,
    attachments: &[Attachment],
) -> (String, Vec<Value>) {
    if attachments.is_empty() {
        return (content.to_string(), Vec::new());
    }
    let mut prompt = content.to_string();
    if !prompt.is_empty() {
        prompt.push_str("\n\n");
    }
    prompt.push_str(&format_attachment_index(attachments));
    let images = attachments.iter().filter_map(parse_image_block).collect();
    (prompt, images)
}

/// Builds an isolated per-run `.jsonl` (`<conv_id>__run__<run_id>.jsonl`) along the exact ancestor chain
/// up to `expected_parent_id` (collapsing side-chat `context_end_message_id` prefixes into `<untrusted_history kind="side_reference">`).
pub fn prepare_isolated_branch_pi_session(
    store: &SqliteStore,
    paths: &PiRuntimePaths,
    conv: &Conversation,
    run_id: &str,
    expected_parent_id: Option<&str>,
) -> AppResult<PreparedPiSession> {
    paths.ensure_dirs()?;
    let chain = match expected_parent_id {
        Some(pid) => ancestors_through_node(store, pid)?,
        None => Vec::new(),
    };
    let inherited_ids = inherited_reference_ids(store, conv.context_end_message_id.as_deref())?;
    let (ref_prefix, local_turns) = split_side_chat_chain(&chain, &inherited_ids);
    let side_ref = compile_side_reference(ref_prefix);

    let session_id = format!("{}__run__{run_id}", conv.id);
    let jsonl_path = paths.sessions_dir.join(format!("{session_id}.jsonl"));
    let cwd = conv
        .worktree_path
        .as_deref()
        .or(conv.workspace_root.as_deref())
        .unwrap_or("");
    let now_iso = Utc::now().to_rfc3339();
    let now_ms = Utc::now().timestamp_millis();

    let mut records: Vec<Value> = vec![json!({
        "type": "session",
        "version": 3,
        "id": session_id,
        "timestamp": conv.created_at,
        "cwd": cwd,
    })];
    let mut prev_id: Option<String> = None;

    if let Some(ref bundle) = side_ref {
        let ref_id = format!("{session_id}-sideref");
        let mut content_blocks = vec![json!({ "type": "text", "text": bundle.content })];
        content_blocks.extend(bundle.attachments.iter().filter_map(parse_image_block));
        records.push(json!({
            "type": "message",
            "id": ref_id,
            "parentId": prev_id,
            "timestamp": now_iso,
            "message": { "role": "user", "content": content_blocks, "timestamp": now_ms }
        }));
        prev_id = Some(ref_id);
    }

    let compactions = store.list_compaction_segments(&conv.id)?;
    let active_comp = compactions
        .iter()
        .rev()
        .find(|s| !s.restored && local_turns.iter().any(|n| n.id == s.end_message_id));
    let start_local_idx = match active_comp {
        Some(seg) => {
            let pos = local_turns
                .iter()
                .position(|n| n.id == seg.end_message_id)
                .map_or(0, |idx| idx + 1);
            let kept_id = local_turns
                .get(pos)
                .map_or_else(|| seg.id.clone(), |n| n.id.clone());
            records.push(json!({
                "type": "compaction",
                "id": seg.id,
                "parentId": prev_id,
                "timestamp": seg.created_at,
                "summary": seg.summary_text,
                "firstKeptEntryId": kept_id,
                "tokensBefore": seg.original_tokens,
            }));
            prev_id = Some(seg.id.clone());
            pos
        }
        None => 0,
    };

    for node in local_turns
        .iter()
        .skip(start_local_idx)
        .filter(|n| !n.muted_from_context)
    {
        match node.role {
            MessageRole::User => {
                let (formatted, imgs) =
                    encode_prompt_and_attachments(&node.content, &node.attachments);
                let mut blocks = vec![json!({ "type": "text", "text": formatted })];
                blocks.extend(imgs);
                records.push(json!({
                    "type": "message",
                    "id": node.id,
                    "parentId": prev_id,
                    "timestamp": node.created_at,
                    "message": {
                        "role": "user",
                        "content": blocks,
                        "timestamp": now_ms
                    }
                }));
                prev_id = Some(node.id.clone());
            }
            MessageRole::Assistant => {
                if !node.content.trim().is_empty()
                    || node.reasoning.as_deref().is_some_and(|r| !r.is_empty())
                {
                    let entry = build_assistant_jsonl_entry(
                        &node.id,
                        prev_id.take(),
                        &node.content,
                        node.reasoning.as_deref(),
                        node.model.as_deref().unwrap_or("gpt-6.1-terra"),
                        node.token_usage.as_ref(),
                        "stop",
                        &node.created_at,
                        now_ms,
                    );
                    records.push(entry);
                    prev_id = Some(node.id.clone());
                }
            }
            MessageRole::System | MessageRole::Tool => {}
        }
    }

    rewrite_jsonl_tail_atomically(&jsonl_path, &[], &records)?;
    let byte_len = fs::metadata(&jsonl_path).map(|m| m.len()).unwrap_or(0);
    Ok(PreparedPiSession {
        session_id,
        jsonl_path,
        offset_before_turn: byte_len,
        reloaded_from_sqlite: true,
        isolated_branch_file: true,
        side_reference: side_ref,
    })
}

/// Ensures `<sessions_dir>/<conv_id>.jsonl` is initialized and anchored at `expected_parent_id`
/// BEFORE the new turn's `(user_message_id, assistant_message_id)` placeholders are appended.
pub fn prepare_conversation_pi_session(
    store: &SqliteStore,
    paths: &PiRuntimePaths,
    conv_id: &str,
    expected_parent_id: Option<&str>,
) -> AppResult<PreparedPiSession> {
    paths.ensure_dirs()?;
    let existing_link = store.pi_session(conv_id)?;
    let needs_force_reexport = match &existing_link {
        None => true,
        Some(link) => {
            let p = Path::new(&link.file);
            if !p.is_file() {
                true
            } else {
                // First flush any unprojected tail from a prior crash.
                let _flushed =
                    store.project_pi_session_incremental(conv_id, &link.session_id, p)?;
                let active_leaf = store
                    .get_active_path_nodes(conv_id)?
                    .last()
                    .map(|n| n.id.clone());
                let cursor = store.get_conversation_projection_cursor(conv_id)?;
                // Re-export if the active branch leaf changed via `switch_branch` / `parent_id`
                // or if legacy SQLite nodes were inserted directly without JSONL entries.
                let entries = store.list_pi_entries(&link.session_id)?;
                let mapped_msg_ids: std::collections::HashSet<&str> = entries
                    .iter()
                    .filter_map(|e| e.message_id.as_deref())
                    .collect();
                let all_nodes = store.get_conversation_nodes(conv_id)?;
                let has_unmapped_node = all_nodes
                    .iter()
                    .any(|n| !mapped_msg_ids.contains(n.id.as_str()));
                let jsonl_tail_msg_id = nearest_entry_message_id(
                    &entries,
                    cursor.as_ref().and_then(|c| c.last_entry_id.as_deref()),
                );
                let branch_diverged = active_leaf.as_deref() != expected_parent_id
                    || jsonl_tail_msg_id.as_deref() != expected_parent_id;
                has_unmapped_node || branch_diverged || cursor.is_none()
            }
        }
    };

    if needs_force_reexport {
        let exported =
            store.export_legacy_conversation_to_jsonl_v3(conv_id, &paths.sessions_dir, true)?;
        return Ok(PreparedPiSession {
            session_id: exported.session_id,
            jsonl_path: exported.jsonl_path,
            offset_before_turn: exported.byte_len,
            reloaded_from_sqlite: true,
            isolated_branch_file: false,
            side_reference: None,
        });
    }

    let link = existing_link.expect("verified Some above");
    let jsonl_path = PathBuf::from(&link.file);
    let cursor = store.get_projection_cursor(&link.session_id)?;
    let file_len = fs::metadata(&jsonl_path).map(|m| m.len()).unwrap_or(0);
    if cursor
        .as_ref()
        .is_some_and(|c| c.indexed_byte_offset > file_len)
    {
        let _rebuilt = rebuild_conversation_projection(store, paths, conv_id)?;
    }
    let offset = cursor.map_or(file_len, |c| c.indexed_byte_offset.min(file_len));
    store.set_pi_session(conv_id, &link.file, &link.session_id)?;
    Ok(PreparedPiSession {
        session_id: link.session_id,
        jsonl_path,
        offset_before_turn: offset,
        reloaded_from_sqlite: false,
        isolated_branch_file: false,
        side_reference: None,
    })
}

pub struct TurnFinalizeInput<'a> {
    pub store: &'a SqliteStore,
    pub paths: &'a PiRuntimePaths,
    pub conv_id: &'a str,
    pub run_id: &'a str,
    pub session_id: &'a str,
    pub jsonl_path: &'a Path,
    pub offset_before_turn: u64,
    pub isolated_branch_file: bool,
    pub has_confirmed_steers: bool,
    pub sync_canonical_jsonl: bool,
    pub user_message_id: &'a str,
    pub assistant_message_id: &'a str,
    pub user_content: &'a str,
    pub user_attachments: &'a [Attachment],
    pub model_id: &'a str,
    pub bot_id: Option<&'a str>,
    pub streamed_content: &'a str,
    pub streamed_reasoning: &'a str,
    pub reasoning_duration_ms: Option<u64>,
    pub token_usage: Option<&'a TokenUsage>,
    pub failed_or_cancelled: bool,
    pub is_retry_existing_user: bool,
}

/// Commits the turn's JSONL v3 tail into SQLite `message_nodes` / `pi_entries` / `SessionProjectionCursor`
/// strictly BEFORE any terminal `RunPhase` event is emitted (`flush-before-terminal`).
/// Returns `true` if `jsonl_path` was modified on disk (requiring `switch_session` before warm-pool reuse).
pub fn finalize_turn_projection(input: TurnFinalizeInput<'_>) -> AppResult<bool> {
    let raw = match fs::read(input.jsonl_path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(err.into()),
    };
    let start = (input.offset_before_turn as usize).min(raw.len());
    let head = &raw[..start];
    let tail = &raw[start..];

    let mut parsed_tail: Vec<Value> = Vec::new();
    for line in tail.split(|&b| b == b'\n') {
        let trimmed = line.strip_suffix(b"\r").unwrap_or(line);
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(val) = serde_json::from_slice::<Value>(trimmed) {
            parsed_tail.push(val);
        }
    }

    let last_prior_id = find_last_entry_id(head);
    let mut id_remap: std::collections::HashMap<String, String> = std::collections::HashMap::new();

    // Locate first user message entry and final non-toolUse assistant message entry in the new tail.
    let first_user_idx = parsed_tail.iter().position(|v| {
        v.get("type").and_then(Value::as_str) == Some("message")
            && v.pointer("/message/role").and_then(Value::as_str) == Some("user")
    });
    if let Some(u_idx) = first_user_idx {
        if let Some(old_uid) = parsed_tail[u_idx].get("id").and_then(Value::as_str) {
            id_remap.insert(old_uid.to_string(), input.user_message_id.to_string());
        }
    }

    let final_asst_idx = parsed_tail.iter().rposition(|v| {
        if v.get("type").and_then(Value::as_str) != Some("message") {
            return false;
        }
        if v.pointer("/message/role").and_then(Value::as_str) != Some("assistant") {
            return false;
        }
        let stop = v
            .pointer("/message/stopReason")
            .and_then(Value::as_str)
            .unwrap_or("stop");
        stop != "toolUse"
    });

    let has_tool_steps = parsed_tail.iter().any(|v| {
        v.pointer("/message/role").and_then(Value::as_str) == Some("toolResult")
            || v.pointer("/message/stopReason").and_then(Value::as_str) == Some("toolUse")
    });

    let tail_asst_text =
        match final_asst_idx.and_then(|idx| extract_assistant_text(&parsed_tail[idx])) {
            Some(text) => text,
            None => String::new(),
        };
    let effective_content = if !input.streamed_content.is_empty()
        && input.streamed_content.len() >= tail_asst_text.len()
    {
        input.streamed_content.to_string()
    } else {
        tail_asst_text
    };
    let effective_reasoning = if !input.streamed_reasoning.is_empty() {
        Some(input.streamed_reasoning.to_string())
    } else {
        final_asst_idx.and_then(|idx| extract_assistant_thinking(&parsed_tail[idx]))
    };

    let has_assistant_payload = !effective_content.is_empty()
        || effective_reasoning
            .as_deref()
            .is_some_and(|r| !r.is_empty())
        || has_tool_steps
        || !input.failed_or_cancelled;

    // Isolated branch or confirmed mid-run steered turns update `assistant_message_id` in-place
    // so `old_parent.active_child_id` (selected sibling) and `confirm_run_inputs` parent links stay untouched.
    if input.isolated_branch_file || input.has_confirmed_steers {
        if has_assistant_payload || input.has_confirmed_steers {
            let _updated = input.store.update_message_content_and_usage(
                input.assistant_message_id,
                &effective_content,
                effective_reasoning.as_deref(),
                input.token_usage,
            )?;
            if let Some(dur) = input.reasoning_duration_ms {
                let _dur_ok = input
                    .store
                    .update_message_reasoning_duration(input.assistant_message_id, Some(dur));
            }
            persist_tail_run_items(
                input.store,
                input.assistant_message_id,
                input.run_id,
                &parsed_tail,
            );
        } else {
            let _deleted = input
                .store
                .delete_message_node(input.assistant_message_id)?;
        }
        if input.isolated_branch_file {
            let _rm = fs::remove_file(input.jsonl_path);
            let _rm_lock = fs::remove_file(format!("{}.lock", input.jsonl_path.display()));
        }
        if input.sync_canonical_jsonl {
            let _synced = input.store.export_legacy_conversation_to_jsonl_v3(
                input.conv_id,
                &input.paths.sessions_dir,
                true,
            );
        }
        return Ok(true);
    }

    if let Some(a_idx) = final_asst_idx {
        if has_assistant_payload {
            if let Some(old_aid) = parsed_tail[a_idx].get("id").and_then(Value::as_str) {
                id_remap.insert(old_aid.to_string(), input.assistant_message_id.to_string());
            }
        } else {
            // Strip empty pre-delta error/abort assistant entry so SQLite contains zero ghost node.
            parsed_tail.remove(a_idx);
        }
    }

    let now_iso = Utc::now().to_rfc3339();
    let now_ms = Utc::now().timestamp_millis();

    // Synthesize user entry if `pi` exited/cancelled before flushing it to `.jsonl`,
    // or drop the duplicate user entry when retrying an existing user node.
    if input.is_retry_existing_user {
        if let Some(u_idx) = first_user_idx {
            parsed_tail.remove(u_idx);
        }
    } else if first_user_idx.is_none() {
        let mut u_entry = json!({
            "type": "message",
            "id": input.user_message_id,
            "parentId": last_prior_id,
            "timestamp": now_iso,
            "message": {
                "role": "user",
                "content": build_user_jsonl_content(input.user_content, input.user_attachments),
                "timestamp": now_ms
            }
        });
        attach_user_meta(&mut u_entry, input.user_attachments, input.bot_id);
        parsed_tail.insert(0, u_entry);
    }

    // Apply ID remapping + metadata enrichment across all tail records.
    for rec in &mut parsed_tail {
        if let Some(obj) = rec.as_object_mut() {
            if let Some(cur_id) = obj.get("id").and_then(Value::as_str).map(str::to_string) {
                if let Some(mapped) = id_remap.get(&cur_id) {
                    obj.insert("id".to_string(), Value::String(mapped.clone()));
                }
            }
            if let Some(cur_pid) = obj
                .get("parentId")
                .and_then(Value::as_str)
                .map(str::to_string)
            {
                if let Some(mapped_p) = id_remap.get(&cur_pid) {
                    obj.insert("parentId".to_string(), Value::String(mapped_p.clone()));
                }
            }
        }
    }

    // Enrich user record metadata (`attachments` / `bot_id`).
    if let Some(u_rec) = parsed_tail
        .iter_mut()
        .find(|v| v.get("id").and_then(Value::as_str) == Some(input.user_message_id))
    {
        attach_user_meta(u_rec, input.user_attachments, input.bot_id);
    }

    if has_assistant_payload {
        let existing_asst_pos = parsed_tail
            .iter()
            .position(|v| v.get("id").and_then(Value::as_str) == Some(input.assistant_message_id));
        if let Some(pos) = existing_asst_pos {
            enrich_assistant_entry(
                &mut parsed_tail[pos],
                &effective_content,
                effective_reasoning.as_deref(),
                input.model_id,
                input.token_usage,
                input.reasoning_duration_ms,
                input.bot_id,
            );
        } else {
            let parent_tail_id = parsed_tail
                .last()
                .and_then(|v| v.get("id").and_then(Value::as_str))
                .map(str::to_string)
                .or_else(|| Some(input.user_message_id.to_string()));
            let stop = if input.failed_or_cancelled {
                "aborted"
            } else {
                "stop"
            };
            let mut synth = build_assistant_jsonl_entry(
                input.assistant_message_id,
                parent_tail_id,
                &effective_content,
                effective_reasoning.as_deref(),
                input.model_id,
                input.token_usage,
                stop,
                &now_iso,
                now_ms,
            );
            enrich_assistant_entry(
                &mut synth,
                &effective_content,
                effective_reasoning.as_deref(),
                input.model_id,
                input.token_usage,
                input.reasoning_duration_ms,
                input.bot_id,
            );
            parsed_tail.push(synth);
        }
    }

    rewrite_jsonl_tail_atomically(input.jsonl_path, head, &parsed_tail)?;

    if !has_assistant_payload {
        let _deleted = input
            .store
            .delete_message_node(input.assistant_message_id)?;
    }

    let _report: ProjectionBatchReport = input.store.project_pi_session_incremental(
        input.conv_id,
        input.session_id,
        input.jsonl_path,
    )?;

    // Ensure `message_nodes` preserves exact `Attachment` ids/mimeTypes when `user_attachments` was non-empty.
    if !input.user_attachments.is_empty() {
        if let Ok(existing_user) = input.store.get_message_node(input.user_message_id) {
            if existing_user.attachments != input.user_attachments {
                let event = TranscriptEvent::MessageEntry {
                    entry_id: input.user_message_id.to_string(),
                    parent_entry_id: existing_user.parent_id,
                    role: MessageRole::User,
                    model: None,
                    content: existing_user.content,
                    reasoning: None,
                    attachments: input.user_attachments.to_vec(),
                    token_usage: None,
                    created_at: existing_user.created_at,
                };
                input
                    .store
                    .upsert_transcript_event(input.conv_id, input.session_id, &event)?;
            }
        }
    }

    if has_assistant_payload {
        if let Some(dur) = input.reasoning_duration_ms {
            let _updated = input
                .store
                .update_message_reasoning_duration(input.assistant_message_id, Some(dur));
        }
    }

    Ok(true)
}

/// Normalizes a newly appended `type: "compaction"` entry in `jsonl_path` so its `id` matches `segment_id`,
/// then runs `project_pi_session_incremental` to advance `SessionProjectionCursor` without duplicating segments.
pub fn project_compaction_tail(
    store: &SqliteStore,
    conv_id: &str,
    session_id: &str,
    jsonl_path: &Path,
    offset_before: u64,
    segment_id: &str,
) -> AppResult<SessionProjectionCursor> {
    let raw = fs::read(jsonl_path)?;
    let start = (offset_before as usize).min(raw.len());
    let head = &raw[..start];
    let tail = &raw[start..];

    let mut parsed_tail: Vec<Value> = Vec::new();
    let mut old_comp_id: Option<String> = None;
    for line in tail.split(|&b| b == b'\n') {
        let trimmed = line.strip_suffix(b"\r").unwrap_or(line);
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(mut val) = serde_json::from_slice::<Value>(trimmed) {
            if val.get("type").and_then(Value::as_str) == Some("compaction") {
                old_comp_id = val.get("id").and_then(Value::as_str).map(str::to_string);
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("id".to_string(), Value::String(segment_id.to_string()));
                }
            } else if let Some(ref prev) = old_comp_id {
                if val.get("parentId").and_then(Value::as_str) == Some(prev.as_str()) {
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert(
                            "parentId".to_string(),
                            Value::String(segment_id.to_string()),
                        );
                    }
                }
            }
            parsed_tail.push(val);
        }
    }
    if !parsed_tail.is_empty() {
        rewrite_jsonl_tail_atomically(jsonl_path, head, &parsed_tail)?;
    }
    let report = store.project_pi_session_incremental(conv_id, session_id, jsonl_path)?;
    let cursor = SessionProjectionCursor {
        session_id: report.session_id,
        conversation_id: conv_id.to_string(),
        jsonl_path: jsonl_path.to_string_lossy().into_owned(),
        indexed_byte_offset: report.indexed_byte_offset,
        last_entry_id: Some(segment_id.to_string()),
        updated_at: Utc::now().to_rfc3339(),
    };
    store.upsert_projection_cursor(&cursor)
}

/// Rebuilds Tier-1 SQLite projection from scratch from `<conv_id>.jsonl` without touching Tier-2 metadata.
pub fn rebuild_conversation_projection(
    store: &SqliteStore,
    paths: &PiRuntimePaths,
    conv_id: &str,
) -> AppResult<ProjectionBatchReport> {
    let path = match store.pi_session(conv_id)? {
        Some(link) => PathBuf::from(link.file),
        None => paths.conversation_session_path(conv_id),
    };
    store.rebuild_pi_session_from_jsonl(conv_id, &path)
}

pub fn cleanup_deleted_conversation_sessions(
    store: &SqliteStore,
    paths: &PiRuntimePaths,
    conv_id: &str,
) {
    if let Ok(Some(cur)) = store.get_conversation_projection_cursor(conv_id) {
        let _removed = store.delete_projection_cursor(&cur.session_id);
    }
    let main_jsonl = paths.conversation_session_path(conv_id);
    let _rm = fs::remove_file(&main_jsonl);
    let _rm_lock = fs::remove_file(format!("{}.lock", main_jsonl.display()));
    if let Ok(entries) = fs::read_dir(&paths.sessions_dir) {
        let bot_prefix = format!("{conv_id}__bot__");
        let run_prefix = format!("{conv_id}__run__");
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str() {
                if name.starts_with(&bot_prefix) || name.starts_with(&run_prefix) {
                    let _rm_sub = fs::remove_file(entry.path());
                }
            }
        }
    }
}

pub(super) fn nearest_entry_message_id(
    entries: &[store::PiEntryRecord],
    start_eid: Option<&str>,
) -> Option<String> {
    let mut cur = start_eid.or_else(|| entries.last().map(|e| e.entry_id.as_str()));
    for _ in 0..=entries.len() {
        let eid = cur?;
        let rec = entries.iter().find(|e| e.entry_id == eid)?;
        if rec.message_id.is_some() {
            return rec.message_id.clone();
        }
        cur = rec.parent_entry_id.as_deref();
    }
    None
}

fn find_last_entry_id(bytes: &[u8]) -> Option<String> {
    for line in bytes.rsplit(|&b| b == b'\n') {
        let trimmed = line.strip_suffix(b"\r").unwrap_or(line);
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(val) = serde_json::from_slice::<Value>(trimmed) {
            if val.get("type").and_then(Value::as_str) != Some("session") {
                if let Some(id) = val.get("id").and_then(Value::as_str) {
                    return Some(id.to_string());
                }
            }
        }
    }
    None
}

fn extract_assistant_text(entry: &Value) -> Option<String> {
    let content = entry.pointer("/message/content")?;
    if let Some(s) = content.as_str() {
        return Some(s.to_string());
    }
    let arr = content.as_array()?;
    let mut out = String::new();
    for block in arr {
        if block.get("type").and_then(Value::as_str) == Some("text") {
            if let Some(t) = block.get("text").and_then(Value::as_str) {
                out.push_str(t);
            }
        }
    }
    Some(out)
}

fn extract_assistant_thinking(entry: &Value) -> Option<String> {
    let arr = entry.pointer("/message/content")?.as_array()?;
    let mut parts = Vec::new();
    for block in arr {
        if block.get("type").and_then(Value::as_str) == Some("thinking") {
            if let Some(t) = block.get("thinking").and_then(Value::as_str) {
                if !t.is_empty() {
                    parts.push(t.to_string());
                }
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

fn build_user_jsonl_content(content: &str, attachments: &[Attachment]) -> Value {
    if attachments.is_empty() {
        return Value::String(content.to_string());
    }
    let mut blocks = vec![json!({ "type": "text", "text": content })];
    for att in attachments {
        let img = (att.kind == "image")
            .then(|| {
                att.data_url_or_path
                    .trim()
                    .strip_prefix("data:")?
                    .split_once(";base64,")
            })
            .flatten();
        match (img, att.text_content()) {
            (Some((mime, b64)), _) => {
                blocks.push(json!({ "type": "image", "data": b64, "mimeType": mime }));
            }
            (None, Some(text)) => {
                blocks.push(json!({
                    "type": "text",
                    "text": format!("<file name=\"{}\">\n{text}\n</file>\n", att.name)
                }));
            }
            (None, None) => {
                let encoded = BASE64.encode(att.data_url_or_path.as_bytes());
                blocks.push(json!({
                    "type": "text",
                    "text": format!("<file name=\"{}\">{encoded}</file>\n", att.name)
                }));
            }
        }
    }
    Value::Array(blocks)
}

fn attach_user_meta(entry: &mut Value, attachments: &[Attachment], bot_id: Option<&str>) {
    if attachments.is_empty() && bot_id.is_none() {
        return;
    }
    if let Some(obj) = entry.as_object_mut() {
        let mut meta = serde_json::Map::new();
        if !attachments.is_empty() {
            if let Ok(att_val) = serde_json::to_value(attachments) {
                meta.insert("attachments".to_string(), att_val);
            }
        }
        if let Some(b) = bot_id {
            meta.insert("botId".to_string(), Value::String(b.to_string()));
        }
        obj.insert("noexpMeta".to_string(), Value::Object(meta));
    }
}

fn build_assistant_jsonl_entry(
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
    let inp = usage.and_then(|u| u.prompt_tokens).unwrap_or(0);
    let out = usage.and_then(|u| u.completion_tokens).unwrap_or(0);
    let total = usage
        .and_then(|u| u.total_tokens)
        .unwrap_or(inp.saturating_add(out));
    let cache = usage.and_then(|u| u.cached_tokens).unwrap_or(0);
    json!({
        "type": "message",
        "id": entry_id,
        "parentId": parent_id,
        "timestamp": ts_iso,
        "message": {
            "role": "assistant",
            "content": blocks,
            "api": "openai-responses",
            "provider": "noexp",
            "model": model_id,
            "usage": {
                "input": inp,
                "output": out,
                "cacheRead": cache,
                "cacheWrite": 0,
                "totalTokens": total,
                "cost": { "input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0, "total": 0.0, "totalFromProvider": false }
            },
            "stopReason": stop_reason,
            "timestamp": ts_ms
        }
    })
}

fn enrich_assistant_entry(
    entry: &mut Value,
    effective_content: &str,
    effective_reasoning: Option<&str>,
    model_id: &str,
    usage: Option<&TokenUsage>,
    reasoning_duration_ms: Option<u64>,
    bot_id: Option<&str>,
) {
    if let Some(msg) = entry.get_mut("message").and_then(Value::as_object_mut) {
        let mut blocks = Vec::new();
        if let Some(r) = effective_reasoning.filter(|s| !s.is_empty()) {
            blocks.push(json!({ "type": "thinking", "thinking": r }));
        }
        blocks.push(json!({ "type": "text", "text": effective_content }));
        msg.insert("content".to_string(), Value::Array(blocks));
        msg.insert("model".to_string(), Value::String(model_id.to_string()));
        if let Some(u) = usage {
            let inp = u.prompt_tokens.unwrap_or(0);
            let out = u.completion_tokens.unwrap_or(0);
            let total = u.total_tokens.unwrap_or(inp.saturating_add(out));
            let cache = u.cached_tokens.unwrap_or(0);
            let mut u_obj = json!({
                "input": inp,
                "output": out,
                "cacheRead": cache,
                "cacheWrite": 0,
                "totalTokens": total,
                "cost": { "input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0, "total": u.cost_usd.unwrap_or(0.0), "totalFromProvider": u.cost_usd.is_some() }
            });
            if let Some(rt) = u.reasoning_tokens {
                u_obj["reasoning"] = json!(rt);
            }
            msg.insert("usage".to_string(), u_obj);
        }
    }
    if let Some(obj) = entry.as_object_mut() {
        let mut meta = serde_json::Map::new();
        meta.insert("hasTokenUsage".to_string(), Value::Bool(usage.is_some()));
        if let Some(dur) = reasoning_duration_ms {
            meta.insert("reasoningDurationMs".to_string(), json!(dur));
        }
        if let Some(b) = bot_id {
            meta.insert("botId".to_string(), Value::String(b.to_string()));
        }
        obj.insert("noexpMeta".to_string(), Value::Object(meta));
    }
}

fn rewrite_jsonl_tail_atomically(
    path: &Path,
    head: &[u8],
    tail_records: &[Value],
) -> AppResult<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".{}.{}.jsonl.tmp",
        path.file_stem().and_then(|s| s.to_str()).unwrap_or("sess"),
        uuid::Uuid::new_v4().simple()
    ));
    let mut out = Vec::with_capacity(head.len() + tail_records.len() * 192);
    out.extend_from_slice(head);
    for rec in tail_records {
        let line = serde_json::to_string(rec)?;
        out.extend_from_slice(line.as_bytes());
        out.push(b'\n');
    }
    let write_res =
        fs::File::create(&tmp).and_then(|mut f| f.write_all(&out).and_then(|()| f.sync_all()));
    if let Err(err) = write_res.and_then(|()| fs::rename(&tmp, path)) {
        let _cleanup = fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

/// Inserts synchronous user & placeholder assistant `MessageNode`s prior to background `pi` spawn.
#[allow(clippy::too_many_arguments)]
pub fn insert_turn_placeholders(
    store: &SqliteStore,
    conv_id: &str,
    parent_id: Option<String>,
    user_message_id: &str,
    assistant_message_id: &str,
    content: &str,
    attachments: Vec<Attachment>,
    model_id: &str,
    bot_id: Option<String>,
) -> AppResult<(MessageNode, MessageNode)> {
    let now = Utc::now().to_rfc3339();
    let mk = |id: &str, pid, role, model, bid, body, atts| MessageNode {
        id: id.to_string(),
        conversation_id: conv_id.to_string(),
        parent_id: pid,
        children_ids: Vec::new(),
        active_child_id: None,
        role,
        model,
        bot_id: bid,
        content: body,
        reasoning: None,
        reasoning_duration_ms: None,
        muted_from_context: false,
        token_count: 0,
        attachments: atts,
        token_usage: None,
        created_at: now.clone(),
    };
    let u = store.insert_message_node(&mk(
        user_message_id,
        parent_id,
        MessageRole::User,
        None,
        None,
        content.to_string(),
        attachments,
    ))?;
    let a = store.insert_message_node(&mk(
        assistant_message_id,
        Some(u.id.clone()),
        MessageRole::Assistant,
        Some(model_id.to_string()),
        bot_id,
        String::new(),
        Vec::new(),
    ))?;
    Ok((u, a))
}

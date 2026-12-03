//! 职责：管理 Tier 1 `pi` JSONL v3 会话游标（`SessionProjectionCursor`）、`TranscriptEvent` 原子增量投影与崩溃安全全量重建。
//! 边界与依赖：位于 `crates/store`，依赖 `base64`、`rusqlite`、`serde_json`、`kernel` 与同层 `pi_exporter` 的 JSONL v3 解析器，供上层 `app::pi` 调用。
//! 核心不变量/约束：游标失步或文件截断自动回退原子全量重建；尾部未闭合残行绝不推进游标；全量重建仅重写 Tier 1 投影表，绝不修改 Tier 2 业务元数据表。

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde_json::{json, Value};

use crate::message_tree::{load_branches, touch_conversation, write_branches};
use crate::messages::insert_message_node;
use crate::pi_exporter::{parse_complete_jsonl_slice, ExportedMessageMeta, ParsedJsonlRecord};
use crate::request_usage::bump_context_epoch;
use crate::run_items::run_items_tokens;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{
    estimate_message_tokens, estimate_tokens, AppError, AppResult, Attachment, ErrorClass,
    MessageNode, MessageRole, RunItem, SessionProjectionCursor, TokenUsage, TranscriptEvent,
};

/// Serialized intermediate tool step `(call_id, tool_name_if_call, body)` persisted in `pi_entries.summary`.
pub(crate) type RawToolItem = (String, Option<String>, String);

fn session_err(msg: impl Into<String>) -> AppError {
    AppError::coded("STO-051", ErrorClass::UserFixable, msg)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiSessionLink {
    pub file: String,
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiEntryRecord {
    pub session_id: String,
    pub conversation_id: String,
    pub entry_id: String,
    pub parent_entry_id: Option<String>,
    pub message_id: Option<String>,
    pub kind: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionBatchReport {
    pub session_id: String,
    pub conversation_id: String,
    pub previous_offset: u64,
    pub indexed_byte_offset: u64,
    pub projected_entries: usize,
    pub had_partial_tail: bool,
    pub rebuilt_from_scratch: bool,
}

pub(crate) struct PiSessionTx<'a> {
    pub tx: &'a Transaction<'a>,
    pub conv_id: &'a str,
    pub sid: &'a str,
}

impl<'a> PiSessionTx<'a> {
    pub(crate) fn put_entry(
        &self,
        eid: &str,
        pid: Option<&str>,
        kind: &str,
        mid: Option<&str>,
        cid: Option<&str>,
        sum: Option<&str>,
        ts: &str,
    ) -> AppResult<()> {
        let sql = "INSERT INTO pi_entries (session_id, conversation_id, entry_id, parent_entry_id, message_id, compaction_id, kind, summary, created_at)
                   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                   ON CONFLICT(session_id, entry_id) DO UPDATE SET
                      parent_entry_id = excluded.parent_entry_id, message_id = excluded.message_id,
                      compaction_id = excluded.compaction_id, kind = excluded.kind, summary = excluded.summary";
        self.tx
            .execute(
                sql,
                params![self.sid, self.conv_id, eid, pid, mid, cid, kind, sum, ts],
            )
            .db()?;
        Ok(())
    }

    fn put_plain(
        &self,
        eid: &str,
        pid: Option<&str>,
        kind: &str,
        sum: Option<&str>,
        ts: &str,
    ) -> AppResult<()> {
        self.put_entry(eid, pid, kind, None, None, sum, ts)
    }
}

impl SqliteStore {
    // integration-test-hook: crates/store/tests/pi_sessions_migration.rs verifies pi session link binding pending Wave 3B app wiring.
    pub fn set_pi_session(&self, conv_id: &str, file: &str, session_id: &str) -> AppResult<()> {
        let sql = "UPDATE conversations SET pi_session_file = ?2, pi_session_id = ?3 WHERE id = ?1";
        if self
            .lock_conn()?
            .execute(sql, params![conv_id, file, session_id])
            .db()?
            == 0
        {
            return Err(AppError::NotFound(format!(
                "Conversation not found: {conv_id}"
            )));
        }
        Ok(())
    }

    pub fn pi_session(&self, conv_id: &str) -> AppResult<Option<PiSessionLink>> {
        let conn = self.lock_read_conn()?;
        let sql = "SELECT pi_session_file, pi_session_id FROM conversations WHERE id = ?1";
        conn.query_row(sql, params![conv_id], |r| {
            let pair = r
                .get::<_, Option<String>>(0)?
                .zip(r.get::<_, Option<String>>(1)?);
            Ok(pair.map(|(file, session_id)| PiSessionLink { file, session_id }))
        })
        .optional()
        .db()?
        .ok_or_else(|| AppError::NotFound(format!("Conversation not found: {conv_id}")))
    }

    pub fn get_projection_cursor(&self, sid: &str) -> AppResult<Option<SessionProjectionCursor>> {
        let conn = self.lock_read_conn()?;
        let sql = "SELECT session_id, conversation_id, jsonl_path, indexed_byte_offset, last_entry_id, updated_at FROM pi_projection_cursors WHERE session_id = ?1";
        conn.query_row(sql, params![sid], row_to_cursor)
            .optional()
            .db()
    }

    // integration-test-hook: crates/store/tests/pi_sessions_migration.rs verifies conversation cursor lookup pending Wave 3B app wiring.
    pub fn get_conversation_projection_cursor(
        &self,
        conv_id: &str,
    ) -> AppResult<Option<SessionProjectionCursor>> {
        let conn = self.lock_read_conn()?;
        let sql = "SELECT p.session_id, p.conversation_id, p.jsonl_path, p.indexed_byte_offset, p.last_entry_id, p.updated_at
                   FROM pi_projection_cursors p LEFT JOIN conversations c ON c.id = p.conversation_id
                   WHERE p.conversation_id = ?1
                   ORDER BY (p.session_id = COALESCE(c.pi_session_id, '')) DESC, p.updated_at DESC LIMIT 1";
        conn.query_row(sql, params![conv_id], row_to_cursor)
            .optional()
            .db()
    }

    pub(crate) fn with_session_tx<T>(
        &self,
        conv_id: &str,
        sid: &str,
        f: impl FnOnce(&PiSessionTx<'_>) -> AppResult<T>,
    ) -> AppResult<T> {
        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .db()?;
        require_conversation_exists(&tx, conv_id)?;
        let out = f(&PiSessionTx {
            tx: &tx,
            conv_id,
            sid,
        })?;
        tx.commit().db()?;
        Ok(out)
    }

    // integration-test-hook: crates/store/tests/pi_sessions_migration.rs verifies cursor CRUD pending Wave 3B app wiring.
    pub fn upsert_projection_cursor(
        &self,
        cursor: &SessionProjectionCursor,
    ) -> AppResult<SessionProjectionCursor> {
        self.with_session_tx(&cursor.conversation_id, &cursor.session_id, |ctx| {
            write_projection_cursor(ctx.tx, cursor)
        })
    }

    // integration-test-hook: crates/store/tests/pi_sessions_migration.rs verifies cursor deletion pending Wave 3B app wiring.
    pub fn delete_projection_cursor(&self, session_id: &str) -> AppResult<bool> {
        let sql = "DELETE FROM pi_projection_cursors WHERE session_id = ?1";
        Ok(self.lock_conn()?.execute(sql, params![session_id]).db()? > 0)
    }

    // integration-test-hook: crates/store/tests/pi_sessions_migration.rs verifies single TranscriptEvent upsert pending Wave 3B app wiring.
    pub fn upsert_transcript_event(
        &self,
        conv_id: &str,
        sid: &str,
        ev: &TranscriptEvent,
    ) -> AppResult<()> {
        self.apply_transcript_events_atomic(conv_id, sid, std::slice::from_ref(ev), None)
            .map(|_| ())
    }

    pub fn apply_transcript_events_atomic(
        &self,
        conv_id: &str,
        sid: &str,
        events: &[TranscriptEvent],
        next_cursor: Option<&SessionProjectionCursor>,
    ) -> AppResult<usize> {
        self.with_session_tx(conv_id, sid, |ctx| {
            let (path_ref, empty_meta) = (
                next_cursor.map(|c| c.jsonl_path.as_str()),
                ExportedMessageMeta::empty(),
            );
            for ev in events {
                apply_transcript_event(ctx, path_ref, ev, &empty_meta)?;
            }
            if let Some(cursor) = next_cursor {
                write_projection_cursor(ctx.tx, cursor)?;
            }
            Ok(events.len())
        })
    }

    // integration-test-hook: crates/store/tests/pi_sessions_migration.rs verifies crash-cursor incremental tailing and partial offset recovery pending Wave 3B app wiring.
    pub fn project_pi_session_incremental(
        &self,
        conv_id: &str,
        session_id: &str,
        jsonl_path: &Path,
    ) -> AppResult<ProjectionBatchReport> {
        let raw = fs::read(jsonl_path)?;
        let (file_len, path_str) = (raw.len() as u64, jsonl_path.to_string_lossy().into_owned());
        let existing = if session_id.trim().is_empty() {
            self.get_conversation_projection_cursor(conv_id)?
        } else {
            self.get_projection_cursor(session_id)?
        };

        if let Some(ref cur) = existing {
            if cur.conversation_id != conv_id {
                return Err(AppError::InvalidInput(format!(
                    "Cursor {} belongs to {}, not {conv_id}",
                    cur.session_id, cur.conversation_id
                )));
            }
            let misaligned = cur.indexed_byte_offset > 0
                && (cur.indexed_byte_offset > file_len
                    || raw[(cur.indexed_byte_offset - 1) as usize] != b'\n');
            if cur.jsonl_path != path_str || misaligned {
                let mut rebuilt = self.rebuild_pi_session_from_jsonl(conv_id, jsonl_path)?;
                rebuilt.previous_offset = cur.indexed_byte_offset;
                return Ok(rebuilt);
            }
        }

        let start = existing.as_ref().map_or(0_u64, |c| c.indexed_byte_offset);
        let (records, consumed, had_partial_tail) =
            parse_complete_jsonl_slice(&raw[start as usize..], start == 0)?;
        let new_offset = start + (consumed as u64);
        let sid = existing
            .as_ref()
            .map(|c| c.session_id.clone())
            .or_else(|| header_session_id(&records))
            .filter(|_| session_id.trim().is_empty())
            .unwrap_or_else(|| session_id.to_string());

        let projected_entries = if consumed > 0 {
            let prev_last = existing.and_then(|c| c.last_entry_id);
            self.with_session_tx(conv_id, &sid, |ctx| {
                apply_records_and_cursor(ctx, &path_str, &records, prev_last, new_offset)
            })?
        } else {
            0
        };

        Ok(ProjectionBatchReport {
            session_id: sid,
            conversation_id: conv_id.to_string(),
            previous_offset: start,
            indexed_byte_offset: new_offset,
            projected_entries,
            had_partial_tail,
            rebuilt_from_scratch: false,
        })
    }

    pub fn rebuild_pi_session_from_jsonl(
        &self,
        conv_id: &str,
        jsonl_path: &Path,
    ) -> AppResult<ProjectionBatchReport> {
        let raw = fs::read(jsonl_path)?;
        let path_str = jsonl_path.to_string_lossy().into_owned();
        let (records, consumed, had_partial_tail) = parse_complete_jsonl_slice(&raw, true)?;
        let sid = header_session_id(&records).ok_or_else(|| {
            session_err(format!(
                "pi JSONL v3 '{}' missing session header",
                jsonl_path.display()
            ))
        })?;

        let projected_entries = self.with_session_tx(conv_id, &sid, |ctx| {
            // Wipe ONLY Tier 1 transcript projection rows (including any stale session cursors); Tier 2 metadata stays intact.
            for tbl in ["pi_entries", "pi_projection_cursors", "compaction_segments", "message_nodes"] {
                ctx.tx
                    .execute(&format!("DELETE FROM {tbl} WHERE conversation_id = ?1"), params![conv_id])
                    .db()?;
            }
            ctx.tx
                .execute("UPDATE conversations SET root_message_id = NULL, pi_session_file = ?2, pi_session_id = ?3 WHERE id = ?1", params![conv_id, &path_str, &sid])
                .db()?;
            apply_records_and_cursor(ctx, &path_str, &records, None, consumed as u64)
        })?;

        Ok(ProjectionBatchReport {
            session_id: sid,
            conversation_id: conv_id.to_string(),
            previous_offset: 0,
            indexed_byte_offset: consumed as u64,
            projected_entries,
            had_partial_tail,
            rebuilt_from_scratch: true,
        })
    }

    // integration-test-hook: crates/store/tests/pi_sessions_migration.rs verifies projected pi_entries inspection pending Wave 3B app wiring.
    pub fn list_pi_entries(&self, session_id: &str) -> AppResult<Vec<PiEntryRecord>> {
        let conn = self.lock_read_conn()?;
        let sql = "SELECT session_id, conversation_id, entry_id, parent_entry_id, message_id, kind, created_at FROM pi_entries WHERE session_id = ?1 ORDER BY rowid ASC";
        let mut stmt = conn.prepare(sql).db()?;
        let rows = stmt
            .query_map(params![session_id], |r| {
                Ok(PiEntryRecord {
                    session_id: r.get(0)?,
                    conversation_id: r.get(1)?,
                    entry_id: r.get(2)?,
                    parent_entry_id: r.get(3)?,
                    message_id: r.get(4)?,
                    kind: r.get(5)?,
                    created_at: r.get(6)?,
                })
            })
            .db()?;
        rows.collect::<Result<Vec<_>, _>>().db()
    }
}

fn header_session_id(records: &[ParsedJsonlRecord]) -> Option<String> {
    match records.first()? {
        ParsedJsonlRecord::Event(TranscriptEvent::SessionHeader { session_id, .. }, _) => {
            Some(session_id.clone())
        }
        _ => None,
    }
}

fn apply_records_and_cursor(
    ctx: &PiSessionTx<'_>,
    jsonl_path: &str,
    records: &[ParsedJsonlRecord],
    mut last_entry_id: Option<String>,
    indexed_byte_offset: u64,
) -> AppResult<usize> {
    let mut projected = 0_usize;
    for rec in records {
        if let Some(eid) = apply_parsed_record(ctx, Some(jsonl_path), rec)? {
            last_entry_id = Some(eid);
            projected += 1;
        }
    }
    write_projection_cursor(
        ctx.tx,
        &SessionProjectionCursor {
            session_id: ctx.sid.to_string(),
            conversation_id: ctx.conv_id.to_string(),
            jsonl_path: jsonl_path.to_string(),
            indexed_byte_offset,
            last_entry_id,
            updated_at: Utc::now().to_rfc3339(),
        },
    )?;
    Ok(projected)
}

fn row_to_cursor(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionProjectionCursor> {
    let raw_offset: i64 = row.get(3)?;
    Ok(SessionProjectionCursor {
        session_id: row.get(0)?,
        conversation_id: row.get(1)?,
        jsonl_path: row.get(2)?,
        indexed_byte_offset: u64::try_from(raw_offset.max(0)).unwrap_or(0),
        last_entry_id: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

pub(crate) fn write_projection_cursor(
    tx: &Transaction<'_>,
    cursor: &SessionProjectionCursor,
) -> AppResult<SessionProjectionCursor> {
    let off = i64::try_from(cursor.indexed_byte_offset)
        .map_err(|_| AppError::Storage("Projection byte offset exceeds i64::MAX".into()))?;
    let updated_at = if cursor.updated_at.trim().is_empty() {
        Utc::now().to_rfc3339()
    } else {
        cursor.updated_at.clone()
    };
    let s = SessionProjectionCursor {
        updated_at,
        ..cursor.clone()
    };
    let sql = "INSERT INTO pi_projection_cursors (session_id, conversation_id, jsonl_path, indexed_byte_offset, last_entry_id, updated_at)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6)
               ON CONFLICT(session_id) DO UPDATE SET
                  conversation_id = excluded.conversation_id, jsonl_path = excluded.jsonl_path,
                  indexed_byte_offset = excluded.indexed_byte_offset, last_entry_id = excluded.last_entry_id, updated_at = excluded.updated_at";
    tx.execute(
        sql,
        params![
            s.session_id,
            s.conversation_id,
            s.jsonl_path,
            off,
            s.last_entry_id,
            s.updated_at
        ],
    )
    .db()?;
    Ok(s)
}

pub(crate) fn require_conversation_exists(conn: &Connection, conv_id: &str) -> AppResult<()> {
    let exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM conversations WHERE id = ?1)",
            params![conv_id],
            |r| r.get(0),
        )
        .db()?;
    if !exists {
        return Err(AppError::NotFound(format!(
            "Conversation not found: {conv_id}"
        )));
    }
    Ok(())
}

fn apply_parsed_record(
    ctx: &PiSessionTx<'_>,
    jsonl_path: Option<&str>,
    record: &ParsedJsonlRecord,
) -> AppResult<Option<String>> {
    match record {
        ParsedJsonlRecord::Event(event, meta) => {
            apply_transcript_event(ctx, jsonl_path, event, meta)
        }
        ParsedJsonlRecord::ToolStep(id, parent, kind, items, ts) => {
            let encoded = serde_json::to_string(items)?;
            ctx.put_plain(id, parent.as_deref(), kind, Some(&encoded), ts)?;
            Ok(Some(id.clone()))
        }
        ParsedJsonlRecord::ContextEdit(id, parent, target, replacement, ts) => {
            ctx.put_plain(
                id,
                parent.as_deref(),
                "context_edit",
                replacement.as_deref(),
                ts,
            )?;
            if let Some(t_msg) = lookup_entry_col(ctx, target, "message_id")? {
                match replacement {
                    None => ctx.tx.execute("UPDATE message_nodes SET muted_from_context = 1 WHERE id = ?1 AND conversation_id = ?2", params![t_msg, ctx.conv_id]).db()?,
                    Some(text) => ctx.tx.execute("UPDATE message_nodes SET muted_from_context = 0, content = ?3 WHERE id = ?1 AND conversation_id = ?2", params![t_msg, ctx.conv_id, text]).db()?,
                };
                bump_context_epoch(ctx.tx, ctx.conv_id)?;
            }
            activate_from_parent_entry(ctx, parent.as_deref())?;
            Ok(Some(id.clone()))
        }
        ParsedJsonlRecord::NonContext(id, parent, kind, ts) => {
            ctx.put_plain(id, parent.as_deref(), kind, None, ts)?;
            activate_from_parent_entry(ctx, parent.as_deref())?;
            Ok(Some(id.clone()))
        }
    }
}

fn apply_transcript_event(
    ctx: &PiSessionTx<'_>,
    jsonl_path: Option<&str>,
    event: &TranscriptEvent,
    meta: &ExportedMessageMeta,
) -> AppResult<Option<String>> {
    match event {
        TranscriptEvent::SessionHeader {
            session_id: hdr_id,
            version,
            ..
        } => {
            if *version == 0 || *version > 3 {
                return Err(session_err(format!(
                    "Unsupported pi session version {version} (expected 1..=3)"
                )));
            }
            if let Some(path) = jsonl_path {
                let eff_id = if hdr_id.trim().is_empty() {
                    ctx.sid
                } else {
                    hdr_id
                };
                let sql = "UPDATE conversations SET pi_session_file = COALESCE(pi_session_file, ?2), pi_session_id = COALESCE(pi_session_id, ?3) WHERE id = ?1";
                ctx.tx
                    .execute(sql, params![ctx.conv_id, path, eff_id])
                    .db()?;
            }
            Ok(None)
        }
        TranscriptEvent::MessageEntry {
            entry_id,
            parent_entry_id,
            role,
            created_at,
            ..
        } => {
            let mid = upsert_projected_message_node(ctx, event, meta)?;
            if *role == MessageRole::Assistant {
                attach_preceding_tool_items(ctx, &mid, parent_entry_id.as_deref(), created_at)?;
            }
            activate_branch_ancestors(ctx.tx, ctx.conv_id, &mid)?;
            ctx.put_entry(
                entry_id,
                parent_entry_id.as_deref(),
                "message",
                Some(&mid),
                None,
                None,
                created_at,
            )?;
            Ok(Some(entry_id.clone()))
        }
        TranscriptEvent::CompactionEntry {
            entry_id,
            parent_entry_id,
            first_kept_entry_id,
            summary,
            tokens_before,
            created_at,
        } => {
            let cid = resolve_scoped_row_id(ctx, entry_id, "compaction_id", "compaction_segments")?;
            let (s_id, e_id, cnt) = resolve_compaction_span(
                ctx,
                entry_id,
                parent_entry_id.as_deref(),
                first_kept_entry_id.as_deref(),
            )?;
            let (comp, tb) = (estimate_tokens(summary), *tokens_before);
            let saved = tb.saturating_sub(comp);
            let sql = "INSERT OR REPLACE INTO compaction_segments (id, conversation_id, level, start_message_id, end_message_id, message_count, original_tokens, compacted_tokens, saved_tokens, summary_text, restored, created_at)
                       VALUES (?1, ?2, 'summary', ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10)";
            let args = params![
                cid,
                ctx.conv_id,
                s_id,
                e_id,
                i64::from(cnt),
                i64::from(tb),
                i64::from(comp),
                i64::from(saved),
                summary,
                created_at
            ];
            ctx.tx.execute(sql, args).db()?;
            bump_context_epoch(ctx.tx, ctx.conv_id)?;
            ctx.put_entry(
                entry_id,
                parent_entry_id.as_deref(),
                "compaction",
                None,
                Some(&cid),
                Some(summary),
                created_at,
            )?;
            activate_from_parent_entry(ctx, parent_entry_id.as_deref())?;
            Ok(Some(entry_id.clone()))
        }
        TranscriptEvent::BranchSummaryEntry {
            entry_id,
            parent_entry_id,
            summary,
            created_at,
            ..
        } => {
            ctx.put_plain(
                entry_id,
                parent_entry_id.as_deref(),
                "branch_summary",
                Some(summary),
                created_at,
            )?;
            activate_from_parent_entry(ctx, parent_entry_id.as_deref())?;
            Ok(Some(entry_id.clone()))
        }
    }
}

fn upsert_projected_message_node(
    ctx: &PiSessionTx<'_>,
    event: &TranscriptEvent,
    meta: &ExportedMessageMeta,
) -> AppResult<String> {
    let TranscriptEvent::MessageEntry {
        entry_id,
        parent_entry_id,
        role,
        model,
        content,
        reasoning,
        attachments,
        token_usage,
        created_at,
    } = event
    else {
        return Err(session_err("Expected MessageEntry variant"));
    };
    let mid = resolve_scoped_row_id(ctx, entry_id, "message_id", "message_nodes")?;
    let parent_id = resolve_nearest_message_id(ctx, parent_entry_id.as_deref())?;
    let atts = if meta.attachments.is_empty() {
        attachments.clone()
    } else {
        meta.attachments.clone()
    };
    let usage = if meta.has_token_usage == Some(false) {
        None
    } else {
        token_usage.clone()
    };
    let node = MessageNode {
        id: mid.clone(),
        conversation_id: ctx.conv_id.to_string(),
        parent_id,
        children_ids: Vec::new(),
        active_child_id: None,
        role: *role,
        model: model.clone(),
        bot_id: meta.bot_id.clone(),
        content: content.clone(),
        reasoning: reasoning.clone(),
        reasoning_duration_ms: meta.reasoning_duration_ms,
        muted_from_context: false,
        token_count: 0,
        attachments: atts,
        token_usage: usage,
        created_at: created_at.clone(),
    };
    let exists: bool = ctx
        .tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM message_nodes WHERE id = ?1)",
            params![mid],
            |r| r.get(0),
        )
        .db()?;
    if !exists {
        insert_message_node(ctx.tx, &node)?;
        return Ok(mid);
    }
    let att_json = serde_json::to_string(&node.attachments)?;
    let use_json = node
        .token_usage
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let tokens =
        i64::from(estimate_message_tokens(&node).saturating_add(run_items_tokens(ctx.tx, &mid)?));
    let dur = meta.reasoning_duration_ms.map(|d| d as i64);
    let sql = "UPDATE message_nodes SET role = ?1, model = ?2, content = ?3, reasoning = ?4,
               reasoning_duration_ms = COALESCE(?5, reasoning_duration_ms), attachments_json = ?6,
               token_usage_json = ?7, token_count = ?8, bot_id = COALESCE(?9, bot_id) WHERE id = ?10 AND conversation_id = ?11";
    let args = params![
        role.as_str(),
        model,
        content,
        reasoning,
        dur,
        att_json,
        use_json,
        tokens,
        meta.bot_id,
        mid,
        ctx.conv_id
    ];
    ctx.tx.execute(sql, args).db()?;
    touch_conversation(ctx.tx, ctx.conv_id, created_at)?;
    Ok(mid)
}

fn lookup_entry_col(ctx: &PiSessionTx<'_>, eid: &str, col: &str) -> AppResult<Option<String>> {
    let sql = format!("SELECT {col} FROM pi_entries WHERE session_id = ?1 AND entry_id = ?2");
    Ok(ctx
        .tx
        .query_row(&sql, params![ctx.sid, eid], |r| r.get(0))
        .optional()
        .db()?
        .flatten())
}

fn resolve_scoped_row_id(
    ctx: &PiSessionTx<'_>,
    eid: &str,
    entry_col: &str,
    table: &str,
) -> AppResult<String> {
    if let Some(existing) = lookup_entry_col(ctx, eid, entry_col)? {
        return Ok(existing);
    }
    let sql = format!("SELECT conversation_id FROM {table} WHERE id = ?1");
    match ctx
        .tx
        .query_row(&sql, params![eid], |r| r.get::<_, String>(0))
        .optional()
        .db()?
    {
        None => Ok(eid.to_string()),
        Some(conv) if conv == ctx.conv_id => Ok(eid.to_string()),
        Some(_) => Ok(format!("{}:{eid}", ctx.sid)),
    }
}

fn walk_entry_ancestors(
    ctx: &PiSessionTx<'_>,
    start_eid: Option<&str>,
) -> AppResult<Vec<(String, Option<String>, String, Option<String>)>> {
    let (mut out, mut visited, mut cursor) =
        (Vec::new(), HashSet::new(), start_eid.map(str::to_owned));
    let sql = "SELECT message_id, parent_entry_id, kind, summary FROM pi_entries WHERE session_id = ?1 AND entry_id = ?2";
    while let Some(eid) = cursor {
        if !visited.insert(eid.clone()) {
            break;
        }
        let Some((msg_id, prev, kind, summary)) = ctx
            .tx
            .query_row(sql, params![ctx.sid, eid], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .optional()
            .db()?
        else {
            break;
        };
        out.push((eid, msg_id, kind, summary));
        cursor = prev;
    }
    Ok(out)
}

fn resolve_nearest_message_id(
    ctx: &PiSessionTx<'_>,
    start: Option<&str>,
) -> AppResult<Option<String>> {
    Ok(walk_entry_ancestors(ctx, start)?
        .into_iter()
        .find_map(|(_, mid, _, _)| mid))
}

fn activate_from_parent_entry(ctx: &PiSessionTx<'_>, parent_eid: Option<&str>) -> AppResult<()> {
    if let Some(anchor) = resolve_nearest_message_id(ctx, parent_eid)? {
        activate_branch_ancestors(ctx.tx, ctx.conv_id, &anchor)?;
    }
    Ok(())
}

fn activate_branch_ancestors(tx: &Transaction<'_>, conv_id: &str, leaf_id: &str) -> AppResult<()> {
    let (mut visited, mut cid) = (HashSet::new(), leaf_id.to_string());
    let sql = "SELECT parent_id FROM message_nodes WHERE id = ?1 AND conversation_id = ?2";
    while visited.insert(cid.clone()) {
        match tx
            .query_row(sql, params![cid, conv_id], |r| {
                r.get::<_, Option<String>>(0)
            })
            .optional()
            .db()?
        {
            None => break,
            Some(Some(pid)) => {
                if let Some(mut b) = load_branches(tx, &pid)? {
                    if b.contains(&cid) {
                        b.select(&pid, &cid)?;
                    } else {
                        b.attach(&cid);
                    }
                    write_branches(tx, &pid, &b)?;
                }
                cid = pid;
            }
            Some(None) => {
                tx.execute(
                    "UPDATE conversations SET root_message_id = ?2 WHERE id = ?1",
                    params![conv_id, cid],
                )
                .db()?;
                break;
            }
        }
    }
    Ok(())
}

fn attach_preceding_tool_items(
    ctx: &PiSessionTx<'_>,
    msg_id: &str,
    parent_eid: Option<&str>,
    ts: &str,
) -> AppResult<()> {
    let mut batches: Vec<(String, Vec<RawToolItem>)> = walk_entry_ancestors(ctx, parent_eid)?
        .into_iter()
        .take_while(|(_, mid, _, _)| mid.is_none())
        .filter(|(_, _, k, _)| matches!(k.as_str(), "assistant_tool_use" | "tool_result"))
        .filter_map(|(_, _, k, s)| Some((k, serde_json::from_str(&s?).ok()?)))
        .collect();
    if batches.is_empty() {
        return Ok(());
    }
    batches.reverse();
    ctx.tx
        .execute(
            "DELETE FROM run_items WHERE message_id = ?1",
            params![msg_id],
        )
        .db()?;
    let (mut cur_turn, mut added) = (0_u32, 0_u32);
    let sql = "INSERT INTO run_items (message_id, run_id, turn, kind, call_id, name, body, tokens, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)";
    for (entry_kind, items) in batches {
        if entry_kind == "assistant_tool_use" {
            cur_turn = cur_turn.saturating_add(1);
        }
        let turn = cur_turn.max(1);
        for (cid, name_opt, body) in items {
            let (kind, item) = match &name_opt {
                Some(name) => (
                    "function_call",
                    RunItem::FunctionCall {
                        call_id: cid.clone(),
                        name: name.clone(),
                        arguments: body.clone(),
                    },
                ),
                None => (
                    "function_call_output",
                    RunItem::FunctionCallOutput {
                        call_id: cid.clone(),
                        output: body.clone(),
                    },
                ),
            };
            let t = item.estimated_tokens();
            added = added.saturating_add(t);
            let args = params![msg_id, ctx.sid, turn, kind, cid, name_opt, body, t, ts];
            ctx.tx.execute(sql, args).db()?;
        }
    }
    if added > 0 {
        ctx.tx
            .execute(
                "UPDATE message_nodes SET token_count = token_count + ?2 WHERE id = ?1",
                params![msg_id, i64::from(added)],
            )
            .db()?;
    }
    Ok(())
}

fn resolve_compaction_span(
    ctx: &PiSessionTx<'_>,
    compaction_eid: &str,
    parent_eid: Option<&str>,
    kept_eid: Option<&str>,
) -> AppResult<(String, String, u32)> {
    let mut chain = walk_entry_ancestors(ctx, parent_eid)?;
    chain.reverse();
    let cutoff = match kept_eid.filter(|&k| k != compaction_eid) {
        Some(kept) => chain
            .iter()
            .position(|(eid, _, _, _)| eid == kept)
            .unwrap_or(chain.len()),
        None => chain.len(),
    };
    let msgs: Vec<String> = chain[..cutoff]
        .iter()
        .filter_map(|(_, m, _, _)| m.clone())
        .collect();
    Ok((
        msgs.first().cloned().unwrap_or_else(String::new),
        msgs.last().cloned().unwrap_or_else(String::new),
        msgs.len() as u32,
    ))
}

pub(crate) fn decode_framed_file_block(raw: &str, eid: &str, idx: usize) -> Option<Attachment> {
    let (name, after) = raw.strip_prefix("<file name=\"")?.split_once("\">")?;
    let body_raw = after
        .strip_suffix("</file>\n")
        .or_else(|| after.strip_suffix("</file>"))?;
    let body = body_raw
        .strip_prefix('\n')
        .and_then(|s| s.strip_suffix('\n'))
        .unwrap_or(body_raw);
    let url = format!(
        "data:text/plain;base64,{}",
        STANDARD.encode(body.as_bytes())
    );
    Some(Attachment {
        id: format!("{eid}-file-{idx}"),
        kind: "file".into(),
        name: name.into(),
        mime_type: "text/plain".into(),
        data_url_or_path: url,
        size_bytes: body.len() as u64,
    })
}

pub(crate) fn decode_tool_calls(blocks: &[Value]) -> Vec<RawToolItem> {
    blocks
        .iter()
        .filter_map(Value::as_object)
        .filter(|b| b.get("type").and_then(Value::as_str) == Some("toolCall"))
        .map(|b| {
            let cid = b
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let name = b
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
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

pub(crate) fn decode_pi_usage(usage: &Value) -> Option<TokenUsage> {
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

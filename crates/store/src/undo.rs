//! 职责：持久化跨 Git 与 pi JSONL 的撤销意图、重做栈及活动历史叶子。
//! 边界与依赖：仅使用真实 SQLite 与现有 JSONL 原子写入器，不执行 Git。
//! 核心不变量：意图先于外部写入持久化；重复恢复使用相同标记 ID；提交阶段与重做栈同事务更新。

use std::fs;
use std::path::Path;

use kernel::{AppError, AppResult, UndoIntent, UndoStage};
use rusqlite::{params, Connection, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::context_store::bump_context_epoch;
use crate::pi_sessions::{activate_branch_ancestors, resolve_nearest_message_id, PiSessionTx};
use crate::repo::{now_iso, query_one, query_opt, query_vec, RowExt};
use crate::{rewrite_jsonl_tail_atomically, DbResultExt, SqliteStore};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoRecord {
    pub intent: UndoIntent,
    pub source_pi_entry_id: Option<String>,
    pub source_git_ref: String,
    pub session_id: String,
    pub session_file: String,
    pub workspace_path: String,
    pub reverses_intent_id: Option<String>,
}

pub(crate) fn history_head(conn: &Connection, conv: &str) -> AppResult<Option<Option<String>>> {
    query_opt(
        conn,
        "SELECT message_id FROM pi_history_heads WHERE conversation_id = ?1",
        [conv],
        |r| r.col(0),
    )
}

pub(crate) fn history_entry(conn: &Connection, conv: &str) -> AppResult<Option<String>> {
    Ok(query_opt(
        conn,
        "SELECT entry_id FROM pi_history_heads WHERE conversation_id = ?1",
        [conv],
        |r| r.col::<Option<String>>(0),
    )?
    .flatten())
}

pub(crate) fn apply_history_head(
    tx: &Transaction<'_>,
    conv: &str,
    sid: &str,
    target: Option<&str>,
) -> AppResult<()> {
    if let Some(entry) = target {
        query_one(tx, "SELECT entry_id FROM pi_entries WHERE session_id = ?1 AND entry_id = ?2 AND conversation_id = ?3", params![sid, entry, conv], || format!("History target entry not found: {entry}"), |r| r.col::<String>(0))?;
    }
    let message_id = resolve_nearest_message_id(
        &PiSessionTx {
            tx,
            conv_id: conv,
            sid,
        },
        target,
    )?;
    if let Some(id) = &message_id {
        activate_branch_ancestors(tx, conv, id)?;
    }
    tx.execute("INSERT INTO pi_history_heads(conversation_id, message_id, entry_id) VALUES (?1, ?2, ?3) ON CONFLICT(conversation_id) DO UPDATE SET message_id = excluded.message_id, entry_id = excluded.entry_id", params![conv, message_id, target]).db()?;
    bump_context_epoch(tx, conv)
}

impl SqliteStore {
    pub fn bind_turn_checkpoint(
        &self,
        conversation_id: &str,
        user_message_id: &str,
        checkpoint_id: &str,
    ) -> AppResult<()> {
        self.with_conn(|conn| {
            let matches: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM message_nodes m JOIN git_checkpoints c ON c.conversation_id = m.conversation_id WHERE m.conversation_id = ?1 AND m.id = ?2 AND m.role = 'user' AND c.id = ?3)", params![conversation_id, user_message_id, checkpoint_id], |r| r.get(0)).db()?;
            if !matches {
                return Err(AppError::InvalidInput("Checkpoint and user turn do not belong to this conversation".into()));
            }
            conn.execute("INSERT INTO pi_turn_checkpoints(conversation_id, user_message_id, checkpoint_id) VALUES (?1, ?2, ?3) ON CONFLICT(conversation_id, user_message_id) DO NOTHING", params![conversation_id, user_message_id, checkpoint_id]).db()?;
            Ok(())
        })
    }

    pub fn turn_checkpoint_id(
        &self,
        conversation_id: &str,
        user_message_id: &str,
    ) -> AppResult<Option<String>> {
        self.with_read(|conn| query_opt(conn, "SELECT checkpoint_id FROM pi_turn_checkpoints WHERE conversation_id = ?1 AND user_message_id = ?2", params![conversation_id, user_message_id], |r| r.col(0)))
    }

    pub fn history_is_positioned(&self, conversation_id: &str) -> AppResult<bool> {
        self.with_read(|conn| Ok(history_head(conn, conversation_id)?.is_some()))
    }

    pub fn require_history_ready(&self, conversation_id: &str) -> AppResult<()> {
        let pending = self.with_read(|conn| {
            conn.query_row("SELECT EXISTS(SELECT 1 FROM undo_intents u JOIN conversations c ON c.id = ?1 WHERE u.stage <> 'committed' AND (u.conversation_id = c.id OR json_extract(u.record_json, '$.workspacePath') = COALESCE(c.worktree_path, c.workspace_root)))", [conversation_id], |r| r.get::<_, bool>(0)).db()
        })?;
        if pending {
            return Err(AppError::InvalidInput("History recovery is unfinished. Restart the application to finish restoring this workspace.".into()));
        }
        Ok(())
    }

    pub fn begin_undo_intent(&self, record: &UndoRecord) -> AppResult<()> {
        if record.intent.stage != UndoStage::Pending
            || !record
                .intent
                .target_git_ref
                .starts_with("refs/noexp/checkpoints/")
            || !record.source_git_ref.starts_with("refs/noexp/checkpoints/")
        {
            return Err(AppError::InvalidInput(
                "Undo intent requires pending stage and anchored checkpoint refs".into(),
            ));
        }
        self.durable_undo_tx(|tx| {
            let pending: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM undo_intents WHERE conversation_id = ?1 AND stage <> 'committed')", [&record.intent.conversation_id], |r| r.get(0)).db()?;
            if pending {
                return Err(AppError::InvalidInput("Recover the unfinished undo before starting another".into()));
            }
            tx.execute("INSERT INTO undo_intents(intent_id, conversation_id, target_pi_entry_id, target_git_ref, stage, record_json, redo_available, created_at) VALUES (?1, ?2, ?3, ?4, 'pending', ?5, 0, ?6)", params![record.intent.intent_id, record.intent.conversation_id, record.intent.target_pi_entry_id, record.intent.target_git_ref, serde_json::to_string(record)?, now_iso()]).db()?;
            Ok(())
        })
    }

    pub fn pending_undo_intents(&self) -> AppResult<Vec<UndoRecord>> {
        self.with_read(|conn| query_vec(conn, "SELECT record_json, stage FROM undo_intents WHERE stage <> 'committed' ORDER BY rowid", [], decode_record))
    }

    pub fn redo_candidate(
        &self,
        conv: &str,
        current: Option<&str>,
    ) -> AppResult<Option<UndoRecord>> {
        self.with_read(|conn| query_opt(conn, "SELECT record_json, stage FROM undo_intents WHERE conversation_id = ?1 AND redo_available = 1 AND target_pi_entry_id IS ?2 ORDER BY rowid DESC LIMIT 1", params![conv, current], decode_record))
    }

    pub fn mark_undo_git_done(&self, intent_id: &str) -> AppResult<()> {
        self.durable_undo_tx(|tx| {
            tx.execute("UPDATE undo_intents SET stage = 'git_done' WHERE intent_id = ?1 AND stage = 'pending'", [intent_id]).db()?;
            Ok(())
        })
    }

    pub fn finish_undo_intent(&self, record: &UndoRecord) -> AppResult<()> {
        self.durable_undo_tx(|tx| {
            let stage: String = query_one(tx, "SELECT stage FROM undo_intents WHERE intent_id = ?1", [&record.intent.intent_id], || "Undo intent missing".into(), |r| r.col(0))?;
            if stage == "committed" {
                return Ok(());
            }
            if stage != "git_done" {
                return Err(AppError::Storage("Undo Git stage has not completed".into()));
            }
            apply_history_head(tx, &record.intent.conversation_id, &record.session_id, record.intent.target_pi_entry_id.as_deref())?;
            tx.execute("UPDATE undo_intents SET stage = 'committed', redo_available = ?2 WHERE intent_id = ?1", params![record.intent.intent_id, record.reverses_intent_id.is_none()]).db()?;
            if let Some(reversed) = &record.reverses_intent_id {
                tx.execute("UPDATE undo_intents SET redo_available = 0 WHERE intent_id = ?1", [reversed]).db()?;
            }
            Ok(())
        })
    }

    /// Writes one opaque native pi entry. Its parent is the restored leaf; pi excludes custom
    /// entries from model context. The stable ID makes a write-before-commit crash replay safe.
    pub fn write_undo_history_marker(&self, record: &UndoRecord) -> AppResult<()> {
        let path = Path::new(&record.session_file);
        let bytes = fs::read(path)?;
        let marker_id = format!("noexp-history-{}", record.intent.intent_id);
        let mut lines: Vec<Value> = Vec::new();
        for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            lines.push(serde_json::from_slice(line)?);
        }
        if !lines
            .iter()
            .any(|line| line.get("id").and_then(Value::as_str) == Some(&marker_id))
        {
            lines.push(json!({"type":"custom", "customType":"noexp.history", "id":marker_id,
                "parentId":record.intent.target_pi_entry_id, "timestamp":now_iso(), "data":{"intentId":record.intent.intent_id}}));
            rewrite_jsonl_tail_atomically(path, &[], &lines)?;
            if let Some(parent) = path.parent() {
                fs::File::open(parent)?.sync_all()?;
            }
        }
        Ok(())
    }

    fn durable_undo_tx<T>(
        &self,
        run: impl FnOnce(&Transaction<'_>) -> AppResult<T>,
    ) -> AppResult<T> {
        let mut conn = self.lock_conn()?;
        conn.execute_batch("PRAGMA synchronous = FULL;").db()?;
        let result = (|| {
            let tx = conn.transaction().db()?;
            let out = run(&tx)?;
            tx.commit().db()?;
            Ok(out)
        })();
        let reset = conn.execute_batch("PRAGMA synchronous = NORMAL;").db();
        match (result, reset) {
            (Err(err), Err(reset)) => Err(AppError::Storage(format!(
                "{err}; failed to restore SQLite synchronization: {reset}"
            ))),
            (Err(err), Ok(())) | (Ok(_), Err(err)) => Err(err),
            (Ok(out), Ok(())) => Ok(out),
        }
    }
}

fn decode_record(row: &rusqlite::Row<'_>) -> AppResult<UndoRecord> {
    let mut record: UndoRecord = serde_json::from_str(&row.col::<String>(0)?)?;
    record.intent.stage = match row.col::<String>(1)?.as_str() {
        "pending" => UndoStage::Pending,
        "git_done" => UndoStage::GitDone,
        "committed" => UndoStage::Committed,
        other => return Err(AppError::Storage(format!("Invalid undo stage: {other}"))),
    };
    Ok(record)
}

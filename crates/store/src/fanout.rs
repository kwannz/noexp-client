//! SQLite CRUD and R5 startup crash recovery for R15 Prompt Fanout sessions & branches
//! (`crates/store/src/fanout.rs`).

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};

use kernel::{AppResult, FanoutBranchSummary, FanoutSessionView, WorktreeMergeOutcome};

use crate::json_column::decode_strict;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

fn parse_u64_col(raw: i64) -> u64 {
    if raw <= 0 {
        return 0;
    }
    match u64::try_from(raw) {
        Ok(v) => v,
        Err(_) => u64::MAX,
    }
}

fn load_fanout_branches(
    conn: &Connection,
    session_id: &str,
) -> AppResult<Vec<FanoutBranchSummary>> {
    let mut stmt = conn
        .prepare(
            "SELECT branch_id, model_id, branch_name, worktree_path, status, reply, error,
                    verification_status, diff, changed_files_json, reported_usage_json, duration_ms
             FROM fanout_branches
             WHERE session_id = ?1
             ORDER BY position ASC, branch_id ASC",
        )
        .db()?;
    let rows = stmt
        .query_map(params![session_id], |row| {
            let changed_json: String = row.get(9)?;
            let usage_json: Option<String> = row.get(10)?;
            let duration_ms: i64 = row.get(11)?;
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, String>(8)?,
                changed_json,
                usage_json,
                duration_ms,
            ))
        })
        .db()?;

    let mut branches = Vec::new();
    for item in rows {
        let (
            branch_id,
            model_id,
            branch_name,
            worktree_path,
            status,
            reply,
            error,
            verification_status,
            diff,
            changed_json,
            usage_json,
            duration_ms,
        ) = item.db()?;
        let changed_files: Vec<String> = decode_strict(
            &changed_json,
            &format!("fanout_branches.changed_files_json for branch '{branch_id}'"),
        )?;
        // Rows written before v029 have no reported usage: the old counters could not
        // tell "the gateway reported 0" from "the gateway reported nothing".
        let usage: Option<kernel::TokenUsage> = usage_json
            .as_deref()
            .map(|raw| {
                decode_strict(
                    raw,
                    &format!("fanout_branches.reported_usage_json for branch '{branch_id}'"),
                )
            })
            .transpose()?;
        branches.push(FanoutBranchSummary {
            branch_id,
            model_id,
            branch_name,
            worktree_path,
            status,
            reply,
            error,
            verification_status,
            diff,
            changed_files,
            prompt_tokens: usage.as_ref().and_then(|u| u.prompt_tokens),
            completion_tokens: usage.as_ref().and_then(|u| u.completion_tokens),
            total_tokens: usage.as_ref().and_then(|u| u.total_tokens),
            duration_ms: parse_u64_col(duration_ms),
        });
    }
    Ok(branches)
}

fn load_fanout_session_by_id(
    conn: &Connection,
    session_id: &str,
) -> AppResult<Option<FanoutSessionView>> {
    let row_opt = conn
        .query_row(
            "SELECT session_id, conversation_id, workspace_root, prompt, base_checkpoint_id,
                    base_sha, status, merged_branch_id, pre_merge_checkpoint_id,
                    merge_outcome_json, created_at, updated_at
             FROM fanout_sessions
             WHERE session_id = ?1",
            params![session_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, String>(11)?,
                ))
            },
        )
        .optional()
        .db()?;

    let Some((
        sid,
        conversation_id,
        workspace_root,
        prompt,
        base_checkpoint_id,
        base_sha,
        status,
        merged_branch_id,
        pre_merge_checkpoint_id,
        merge_outcome_json,
        created_at,
        updated_at,
    )) = row_opt
    else {
        return Ok(None);
    };

    let merge_outcome: Option<WorktreeMergeOutcome> = match merge_outcome_json {
        Some(raw) if !raw.trim().is_empty() => Some(decode_strict(
            &raw,
            &format!("fanout_sessions.merge_outcome_json for session '{sid}'"),
        )?),
        Some(_) | None => None,
    };
    let branches = load_fanout_branches(conn, &sid)?;
    Ok(Some(FanoutSessionView {
        session_id: sid,
        conversation_id,
        workspace_root,
        prompt,
        base_checkpoint_id,
        base_sha,
        status,
        merged_branch_id,
        pre_merge_checkpoint_id,
        merge_outcome,
        branches,
        created_at,
        updated_at,
    }))
}

impl SqliteStore {
    pub fn save_fanout_session(&self, session: &FanoutSessionView) -> AppResult<FanoutSessionView> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let now = Utc::now().to_rfc3339();
        let created_at = if session.created_at.trim().is_empty() {
            now.clone()
        } else {
            session.created_at.clone()
        };
        let updated_at = now.clone();
        let merge_outcome_json: Option<String> = match &session.merge_outcome {
            Some(outcome) => Some(serde_json::to_string(outcome)?),
            None => None,
        };

        tx.execute(
            "INSERT INTO fanout_sessions (
                session_id, conversation_id, workspace_root, prompt, base_checkpoint_id,
                base_sha, status, merged_branch_id, pre_merge_checkpoint_id,
                merge_outcome_json, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
            ON CONFLICT(session_id) DO UPDATE SET
                conversation_id = excluded.conversation_id,
                workspace_root = excluded.workspace_root,
                prompt = excluded.prompt,
                base_checkpoint_id = excluded.base_checkpoint_id,
                base_sha = excluded.base_sha,
                status = excluded.status,
                merged_branch_id = excluded.merged_branch_id,
                pre_merge_checkpoint_id = excluded.pre_merge_checkpoint_id,
                merge_outcome_json = excluded.merge_outcome_json,
                updated_at = excluded.updated_at",
            params![
                session.session_id,
                session.conversation_id,
                session.workspace_root,
                session.prompt,
                session.base_checkpoint_id,
                session.base_sha,
                session.status,
                session.merged_branch_id,
                session.pre_merge_checkpoint_id,
                merge_outcome_json,
                created_at,
                updated_at,
            ],
        )
        .db()?;

        for (pos, branch) in session.branches.iter().enumerate() {
            let changed_json = serde_json::to_string(&branch.changed_files)?;
            let pos_i64 = match i64::try_from(pos) {
                Ok(v) => v,
                Err(_) => i64::MAX,
            };
            let dur_i64 = match i64::try_from(branch.duration_ms) {
                Ok(v) => v,
                Err(_) => i64::MAX,
            };
            let usage_json = serde_json::to_string(&kernel::TokenUsage {
                prompt_tokens: branch.prompt_tokens,
                completion_tokens: branch.completion_tokens,
                total_tokens: branch.total_tokens,
                cost_usd: None,
                cached_tokens: None,
                reasoning_tokens: None,
            })?;
            tx.execute(
                "INSERT INTO fanout_branches (
                    branch_id, session_id, position, model_id, branch_name, worktree_path,
                    status, reply, error, verification_status, diff, changed_files_json,
                    reported_usage_json, duration_ms, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                ON CONFLICT(branch_id) DO UPDATE SET
                    position = excluded.position,
                    model_id = excluded.model_id,
                    branch_name = excluded.branch_name,
                    worktree_path = excluded.worktree_path,
                    status = excluded.status,
                    reply = excluded.reply,
                    error = excluded.error,
                    verification_status = excluded.verification_status,
                    diff = excluded.diff,
                    changed_files_json = excluded.changed_files_json,
                    reported_usage_json = excluded.reported_usage_json,
                    duration_ms = excluded.duration_ms,
                    updated_at = excluded.updated_at",
                params![
                    branch.branch_id,
                    session.session_id,
                    pos_i64,
                    branch.model_id,
                    branch.branch_name,
                    branch.worktree_path,
                    branch.status,
                    branch.reply,
                    branch.error,
                    branch.verification_status,
                    branch.diff,
                    changed_json,
                    usage_json,
                    dur_i64,
                    updated_at,
                ],
            )
            .db()?;
        }

        tx.commit().db()?;
        let mut saved = session.clone();
        saved.created_at = created_at;
        saved.updated_at = updated_at;
        Ok(saved)
    }

    pub fn get_fanout_session(
        &self,
        session_id: Option<&str>,
        conversation_id: Option<&str>,
    ) -> AppResult<Option<FanoutSessionView>> {
        let conn = self.lock_conn()?;
        if let Some(sid) = session_id.map(str::trim).filter(|s| !s.is_empty()) {
            return load_fanout_session_by_id(&conn, sid);
        }
        if let Some(cid) = conversation_id.map(str::trim).filter(|s| !s.is_empty()) {
            let latest_id: Option<String> = conn
                .query_row(
                    "SELECT session_id FROM fanout_sessions
                     WHERE conversation_id = ?1
                     ORDER BY updated_at DESC, created_at DESC
                     LIMIT 1",
                    params![cid],
                    |row| row.get(0),
                )
                .optional()
                .db()?;
            if let Some(sid) = latest_id {
                return load_fanout_session_by_id(&conn, &sid);
            }
        }
        Ok(None)
    }

    /// R5 Startup Crash Recovery for Prompt Fanout sessions & branches:
    /// transitions every in-progress (`pending`/`running`) fanout session and branch to
    /// `interrupted` without auto-continuing, returning the recovered sessions.
    pub fn recover_interrupted_fanouts(&self) -> AppResult<Vec<FanoutSessionView>> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let now = Utc::now().to_rfc3339();

        let mut session_ids: Vec<String> = Vec::new();
        {
            let mut stmt = tx
                .prepare(
                    "SELECT DISTINCT fs.session_id
                     FROM fanout_sessions fs
                     LEFT JOIN fanout_branches fb ON fb.session_id = fs.session_id
                     WHERE fs.status IN ('pending', 'running')
                        OR fb.status IN ('pending', 'running')
                     ORDER BY fs.created_at ASC",
                )
                .db()?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0)).db()?;
            for row in rows {
                session_ids.push(row.db()?);
            }
        }

        if session_ids.is_empty() {
            return Ok(Vec::new());
        }

        for sid in &session_ids {
            tx.execute(
                "UPDATE fanout_branches
                 SET status = 'interrupted',
                     verification_status = CASE
                         WHEN verification_status IN ('pending', 'running') THEN 'interrupted'
                         ELSE verification_status
                     END,
                     error = COALESCE(error, 'Interrupted by application restart (R5)'),
                     updated_at = ?2
                 WHERE session_id = ?1
                   AND status IN ('pending', 'running')",
                params![sid, now],
            )
            .db()?;
            tx.execute(
                "UPDATE fanout_sessions
                 SET status = 'interrupted',
                     updated_at = ?2
                 WHERE session_id = ?1
                   AND status IN ('pending', 'running')",
                params![sid, now],
            )
            .db()?;
        }

        let mut recovered = Vec::with_capacity(session_ids.len());
        for sid in &session_ids {
            if let Some(view) = load_fanout_session_by_id(&tx, sid)? {
                recovered.push(view);
            }
        }
        tx.commit().db()?;
        Ok(recovered)
    }
}

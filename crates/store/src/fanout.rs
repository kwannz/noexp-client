//! 职责：管理多模型扇出对比会话与分支（`fanout_sessions`、`fanout_branches`）的 SQLite CRUD 及启动崩溃恢复（`R5`/`R15`）。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo`、`crate::json_column::decode_strict` 与 `kernel::FanoutSessionView`。
//! 核心不变量/约束：重启恢复将所有 `pending`/`running` 会话与分支原子置为 `interrupted`，绝不自动续跑；严格区分网关真实上报 `TokenUsage` 与未上报状态。

use kernel::{AppResult, FanoutBranchSummary, FanoutSessionView, TokenUsage, WorktreeMergeOutcome};
use rusqlite::{params, Connection};

use crate::json_column::decode_strict;
use crate::repo::{now_iso, opt_trimmed, query_opt, query_vec, ts_or_now, RowExt};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

fn load_fanout_branches(
    conn: &Connection,
    session_id: &str,
) -> AppResult<Vec<FanoutBranchSummary>> {
    query_vec(
        conn,
        "SELECT branch_id, model_id, branch_name, worktree_path, status, reply, error,
                verification_status, diff, changed_files_json, reported_usage_json, duration_ms
         FROM fanout_branches WHERE session_id = ?1 ORDER BY position ASC, branch_id ASC",
        params![session_id],
        |r| {
            let branch_id: String = r.col(0)?;
            let changed_files: Vec<String> = decode_strict(
                &r.col::<String>(9)?,
                &format!("fanout_branches.changed_files_json for branch '{branch_id}'"),
            )?;
            let usage: Option<TokenUsage> = r
                .col::<Option<String>>(10)?
                .as_deref()
                .map(|raw| {
                    decode_strict(
                        raw,
                        &format!("fanout_branches.reported_usage_json for branch '{branch_id}'"),
                    )
                })
                .transpose()?;
            Ok(FanoutBranchSummary {
                branch_id,
                model_id: r.col(1)?,
                branch_name: r.col(2)?,
                worktree_path: r.col(3)?,
                status: r.col(4)?,
                reply: r.col(5)?,
                error: r.col(6)?,
                verification_status: r.col(7)?,
                diff: r.col(8)?,
                changed_files,
                prompt_tokens: usage.as_ref().and_then(|u| u.prompt_tokens),
                completion_tokens: usage.as_ref().and_then(|u| u.completion_tokens),
                total_tokens: usage.as_ref().and_then(|u| u.total_tokens),
                duration_ms: u64::try_from(r.col::<i64>(11)?.max(0)).unwrap_or(u64::MAX),
            })
        },
    )
}

fn load_fanout_session_by_id(
    conn: &Connection,
    session_id: &str,
) -> AppResult<Option<FanoutSessionView>> {
    query_opt(
        conn,
        "SELECT session_id, conversation_id, workspace_root, prompt, base_checkpoint_id,
                base_sha, status, merged_branch_id, pre_merge_checkpoint_id,
                merge_outcome_json, created_at, updated_at
         FROM fanout_sessions WHERE session_id = ?1",
        params![session_id],
        |r| {
            let sid: String = r.col(0)?;
            let merge_outcome: Option<WorktreeMergeOutcome> = match r.col::<Option<String>>(9)? {
                Some(raw) if !raw.trim().is_empty() => Some(decode_strict(
                    &raw,
                    &format!("fanout_sessions.merge_outcome_json for session '{sid}'"),
                )?),
                _ => None,
            };
            let branches = load_fanout_branches(conn, &sid)?;
            Ok(FanoutSessionView {
                session_id: sid,
                conversation_id: r.col(1)?,
                workspace_root: r.col(2)?,
                prompt: r.col(3)?,
                base_checkpoint_id: r.col(4)?,
                base_sha: r.col(5)?,
                status: r.col(6)?,
                merged_branch_id: r.col(7)?,
                pre_merge_checkpoint_id: r.col(8)?,
                merge_outcome,
                branches,
                created_at: r.col(10)?,
                updated_at: r.col(11)?,
            })
        },
    )
}

impl SqliteStore {
    pub fn save_fanout_session(&self, session: &FanoutSessionView) -> AppResult<FanoutSessionView> {
        let now = now_iso();
        let created_at = ts_or_now(&session.created_at, &now);
        let merge_outcome_json = session
            .merge_outcome
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        self.in_tx(|tx| {
            tx.execute(
                "INSERT INTO fanout_sessions (
                    session_id, conversation_id, workspace_root, prompt, base_checkpoint_id,
                    base_sha, status, merged_branch_id, pre_merge_checkpoint_id,
                    merge_outcome_json, created_at, updated_at
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                ON CONFLICT(session_id) DO UPDATE SET
                    conversation_id = excluded.conversation_id, workspace_root = excluded.workspace_root,
                    prompt = excluded.prompt, base_checkpoint_id = excluded.base_checkpoint_id,
                    base_sha = excluded.base_sha, status = excluded.status,
                    merged_branch_id = excluded.merged_branch_id, pre_merge_checkpoint_id = excluded.pre_merge_checkpoint_id,
                    merge_outcome_json = excluded.merge_outcome_json, updated_at = excluded.updated_at",
                params![
                    session.session_id, session.conversation_id, session.workspace_root, session.prompt,
                    session.base_checkpoint_id, session.base_sha, session.status, session.merged_branch_id,
                    session.pre_merge_checkpoint_id, merge_outcome_json, created_at, now,
                ],
            )
            .db()?;
            for (pos, b) in session.branches.iter().enumerate() {
                let changed_json = serde_json::to_string(&b.changed_files)?;
                let usage_json = serde_json::to_string(&TokenUsage {
                    prompt_tokens: b.prompt_tokens,
                    completion_tokens: b.completion_tokens,
                    total_tokens: b.total_tokens,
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
                        position = excluded.position, model_id = excluded.model_id, branch_name = excluded.branch_name,
                        worktree_path = excluded.worktree_path, status = excluded.status, reply = excluded.reply,
                        error = excluded.error, verification_status = excluded.verification_status, diff = excluded.diff,
                        changed_files_json = excluded.changed_files_json, reported_usage_json = excluded.reported_usage_json,
                        duration_ms = excluded.duration_ms, updated_at = excluded.updated_at",
                    params![
                        b.branch_id, session.session_id, i64::try_from(pos).unwrap_or(i64::MAX),
                        b.model_id, b.branch_name, b.worktree_path, b.status, b.reply, b.error,
                        b.verification_status, b.diff, changed_json, usage_json,
                        i64::try_from(b.duration_ms).unwrap_or(i64::MAX), now,
                    ],
                )
                .db()?;
            }
            Ok(())
        })?;
        Ok(FanoutSessionView {
            created_at,
            updated_at: now,
            ..session.clone()
        })
    }

    pub fn get_fanout_session(
        &self,
        session_id: Option<&str>,
        conversation_id: Option<&str>,
    ) -> AppResult<Option<FanoutSessionView>> {
        self.with_conn(|c| {
            if let Some(sid) = opt_trimmed(session_id) {
                return load_fanout_session_by_id(c, sid);
            }
            let Some(cid) = opt_trimmed(conversation_id) else {
                return Ok(None);
            };
            let Some(sid) = query_opt(
                c,
                "SELECT session_id FROM fanout_sessions WHERE conversation_id = ?1 ORDER BY updated_at DESC, created_at DESC LIMIT 1",
                params![cid],
                |r| r.col::<String>(0),
            )?
            else {
                return Ok(None);
            };
            load_fanout_session_by_id(c, &sid)
        })
    }

    pub fn recover_interrupted_fanouts(&self) -> AppResult<Vec<FanoutSessionView>> {
        self.in_tx(|tx| {
            let now = now_iso();
            let session_ids = query_vec(
                tx,
                "SELECT DISTINCT fs.session_id FROM fanout_sessions fs
                 LEFT JOIN fanout_branches fb ON fb.session_id = fs.session_id
                 WHERE fs.status IN ('pending', 'running') OR fb.status IN ('pending', 'running')
                 ORDER BY fs.created_at ASC",
                [],
                |r| r.col::<String>(0),
            )?;
            let mut recovered = Vec::with_capacity(session_ids.len());
            for sid in &session_ids {
                tx.execute(
                    "UPDATE fanout_branches SET status = 'interrupted',
                         verification_status = CASE WHEN verification_status IN ('pending', 'running') THEN 'interrupted' ELSE verification_status END,
                         error = COALESCE(error, 'Interrupted by application restart (R5)'), updated_at = ?2
                     WHERE session_id = ?1 AND status IN ('pending', 'running')",
                    params![sid, now],
                )
                .db()?;
                tx.execute(
                    "UPDATE fanout_sessions SET status = 'interrupted', updated_at = ?2
                     WHERE session_id = ?1 AND status IN ('pending', 'running')",
                    params![sid, now],
                )
                .db()?;
                if let Some(view) = load_fanout_session_by_id(tx, sid)? {
                    recovered.push(view);
                }
            }
            Ok(recovered)
        })
    }
}

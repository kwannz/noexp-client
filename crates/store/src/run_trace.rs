use std::collections::HashSet;

use chrono::{Duration, Utc};
use rusqlite::{params, OptionalExtension, Row};

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppResult, RunPhase, InterruptedRunInfo, RunTraceEvent};

/// Section 7.2 / 7.4: Run trace records are retained for 30 days.
pub const RUN_TRACE_RETENTION_DAYS: i64 = 30;

fn phase_to_db(phase: RunPhase) -> &'static str {
    match phase {
        RunPhase::Idle => "idle",
        RunPhase::CompilingPrompt => "compiling_prompt",
        RunPhase::Streaming => "streaming",
        RunPhase::ExecutingTool => "executing_tool",
        RunPhase::AwaitingApproval => "awaiting_approval",
        RunPhase::SelfHealing => "self_healing",
        RunPhase::Completed => "completed",
        RunPhase::Cancelled => "cancelled",
        RunPhase::Failed => "failed",
        RunPhase::Interrupted => "interrupted",
    }
}

impl SqliteStore {
    pub fn append_run_trace(&self, event: &RunTraceEvent) -> AppResult<()> {
        let conn = self.lock_conn()?;
        let ts = if event.ts.trim().is_empty() {
            Utc::now().to_rfc3339()
        } else {
            event.ts.clone()
        };

        conn.execute(
            "INSERT INTO run_trace (
                run_id, parent_run_id, conversation_id, seq, ts, phase,
                turn, attempt, step, role, event, error_code, summary
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                event.run_id,
                event.parent_run_id,
                event.conversation_id,
                event.seq as i64,
                ts,
                event.phase,
                event.turn as i64,
                event.attempt as i64,
                event.step as i64,
                event.role,
                event.event,
                event.error_code,
                event.summary,
            ],
        )
        .db()?;

        if event.seq <= 1 {
            let cutoff = (Utc::now() - Duration::days(RUN_TRACE_RETENTION_DAYS)).to_rfc3339();
            let pruned = conn
                .execute("DELETE FROM run_trace WHERE ts < ?1", params![cutoff])
                .db()?;
            if pruned > 0 {
                tracing::debug!(
                    code = "STO-020",
                    pruned,
                    cutoff = %cutoff,
                    "Pruned expired run_trace rows older than 30 days"
                );
            }
        }
        Ok(())
    }

    pub fn list_run_trace(
        &self,
        run_id: Option<&str>,
        conversation_id: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<RunTraceEvent>> {
        let conn = self.lock_conn()?;
        let cap = limit.clamp(1, 2000) as i64;

        let mut events = if let Some(rid) = run_id.map(str::trim).filter(|s| !s.is_empty()) {
            let mut stmt = conn
                .prepare(
                    "SELECT run_id, parent_run_id, conversation_id, seq, ts, phase,
                            turn, attempt, step, role, event, error_code, summary
                     FROM run_trace
                     WHERE run_id = ?1 OR parent_run_id = ?1
                     ORDER BY id ASC
                     LIMIT ?2",
                )
                .db()?;
            let rows = stmt.query_map(params![rid, cap], row_to_trace).db()?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.db()?);
            }
            out
        } else if let Some(cid) = conversation_id.map(str::trim).filter(|s| !s.is_empty()) {
            let mut stmt = conn
                .prepare(
                    "SELECT run_id, parent_run_id, conversation_id, seq, ts, phase,
                            turn, attempt, step, role, event, error_code, summary
                     FROM (
                         SELECT id, run_id, parent_run_id, conversation_id, seq, ts, phase,
                                turn, attempt, step, role, event, error_code, summary
                         FROM run_trace
                         WHERE conversation_id = ?1
                         ORDER BY id DESC
                         LIMIT ?2
                     )
                     ORDER BY id ASC",
                )
                .db()?;
            let rows = stmt.query_map(params![cid, cap], row_to_trace).db()?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.db()?);
            }
            out
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT run_id, parent_run_id, conversation_id, seq, ts, phase,
                            turn, attempt, step, role, event, error_code, summary
                     FROM (
                         SELECT id, run_id, parent_run_id, conversation_id, seq, ts, phase,
                                turn, attempt, step, role, event, error_code, summary
                         FROM run_trace
                         ORDER BY id DESC
                         LIMIT ?1
                     )
                     ORDER BY id ASC",
                )
                .db()?;
            let rows = stmt.query_map(params![cap], row_to_trace).db()?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.db()?);
            }
            out
        };

        events.shrink_to_fit();
        Ok(events)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_run_state(
        &self,
        run_id: &str,
        parent_run_id: Option<&str>,
        conversation_id: &str,
        assistant_message_id: &str,
        model_id: &str,
        phase: RunPhase,
    ) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let now = Utc::now().to_rfc3339();
        let phase_str = phase_to_db(phase);
        let ended_at: Option<&str> = if phase.is_terminal() {
            Some(now.as_str())
        } else {
            None
        };
        tx.execute(
            "INSERT INTO runs (
                run_id, parent_run_id, conversation_id, assistant_message_id,
                model_id, phase, started_at, updated_at, ended_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8)
             ON CONFLICT(run_id) DO UPDATE SET
                phase = excluded.phase,
                updated_at = excluded.updated_at,
                ended_at = COALESCE(runs.ended_at, excluded.ended_at)
             WHERE runs.phase NOT IN ('completed', 'cancelled', 'failed', 'interrupted')",
            params![
                run_id,
                parent_run_id,
                conversation_id,
                assistant_message_id,
                model_id,
                phase_str,
                now,
                ended_at,
            ],
        )
        .db()?;
        if phase.is_terminal() {
            let restored = tx.execute(
                "UPDATE queued_messages SET status = 'pending', dispatched_run_id = NULL, updated_at = ?1
                 WHERE dispatched_run_id = ?2 AND status = 'awaiting_confirmation'",
                params![now, run_id],
            ).db()?;
            if restored > 0 {
                tx.execute(
                    "INSERT INTO conversation_queue_state (conversation_id, paused, pause_reason, updated_at)
                     VALUES (?1, 1, 'input_delivery_unconfirmed', ?2)
                     ON CONFLICT(conversation_id) DO UPDATE SET
                     paused = 1, pause_reason = excluded.pause_reason, updated_at = excluded.updated_at",
                    params![conversation_id, now],
                ).db()?;
            }
        }
        tx.commit().db()?;
        Ok(())
    }

    pub fn update_run_tool_state(
        &self,
        run_id: &str,
        tool_name: &str,
        status: &str,
    ) -> AppResult<()> {
        let conn = self.lock_conn()?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE runs
             SET last_tool_name = ?2, last_tool_status = ?3, updated_at = ?4
             WHERE run_id = ?1",
            params![run_id, tool_name, status, now],
        )
        .db()?;
        Ok(())
    }

    /// Startup crash recovery (Card 1.7 / M18 R5):
    /// Transitions every in-progress run (from `runs` and any unclosed `run_start` in `run_trace`)
    /// to terminal `interrupted`, writes `tool_interrupted` (unknown outcome) if a tool call was
    /// in flight, writes terminal `run_interrupted`, and preserves all partial message content.
    pub fn recover_interrupted_runs(&self) -> AppResult<Vec<InterruptedRunInfo>> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let now = Utc::now().to_rfc3339();

        struct RecoveryCandidate {
            run_id: String,
            parent_run_id: Option<String>,
            conversation_id: String,
            assistant_message_id: String,
            model_id: String,
            last_tool_name: Option<String>,
            had_in_progress_tool: bool,
        }

        let mut candidates: Vec<RecoveryCandidate> = Vec::new();
        let mut seen_run_ids: HashSet<String> = HashSet::new();

        {
            let mut stmt = tx
                .prepare(
                    "SELECT run_id, parent_run_id, conversation_id, assistant_message_id,
                            model_id, last_tool_name, last_tool_status
                     FROM runs
                     WHERE phase NOT IN ('completed', 'cancelled', 'failed', 'interrupted')
                     ORDER BY started_at ASC",
                )
                .db()?;
            let rows = stmt
                .query_map([], |row| {
                    let run_id: String = row.get(0)?;
                    let parent_run_id: Option<String> = row.get(1)?;
                    let conversation_id: String = row.get(2)?;
                    let assistant_message_id: String = row.get(3)?;
                    let model_id: String = row.get(4)?;
                    let last_tool_name: Option<String> = row.get(5)?;
                    let last_tool_status: Option<String> = row.get(6)?;
                    Ok((
                        run_id,
                        parent_run_id,
                        conversation_id,
                        assistant_message_id,
                        model_id,
                        last_tool_name,
                        last_tool_status,
                    ))
                })
                .db()?;
            for row in rows {
                let (
                    run_id,
                    parent_run_id,
                    conversation_id,
                    assistant_message_id,
                    model_id,
                    last_tool_name,
                    last_tool_status,
                ) = row.db()?;
                seen_run_ids.insert(run_id.clone());
                let had_in_progress_tool = last_tool_status.as_deref() == Some("in_progress");
                candidates.push(RecoveryCandidate {
                    run_id,
                    parent_run_id,
                    conversation_id,
                    assistant_message_id,
                    model_id,
                    last_tool_name,
                    had_in_progress_tool,
                });
            }
        }

        // Also detect unclosed `run_start` rows in `run_trace` that have no `runs` entry
        // (e.g., pre-v010 crashes or direct trace-backed runs).
        {
            let mut stmt = tx
                .prepare(
                    "SELECT rt.run_id, rt.parent_run_id, rt.conversation_id
                     FROM run_trace rt
                     INNER JOIN (
                         SELECT run_id, MAX(id) AS max_id
                         FROM run_trace
                         WHERE run_id IN (SELECT DISTINCT run_id FROM run_trace WHERE event = 'run_start')
                         GROUP BY run_id
                     ) latest ON rt.id = latest.max_id
                     WHERE rt.phase NOT IN ('completed', 'cancelled', 'failed', 'interrupted')
                     ORDER BY rt.id ASC",
                )
                .db()?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })
                .db()?;
            let mut trace_only: Vec<(String, Option<String>, String)> = Vec::new();
            for row in rows {
                trace_only.push(row.db()?);
            }
            for (run_id, parent_run_id, conversation_id) in trace_only {
                if !seen_run_ids.insert(run_id.clone()) {
                    continue;
                }
                let assistant_msg_opt: Option<String> = tx
                    .query_row(
                        "SELECT id FROM message_nodes
                         WHERE conversation_id = ?1 AND role = 'assistant'
                         ORDER BY rowid DESC LIMIT 1",
                        params![conversation_id],
                        |row| row.get(0),
                    )
                    .optional()
                    .db()?;
                let assistant_message_id = match assistant_msg_opt {
                    Some(id) => id,
                    None => String::new(),
                };
                candidates.push(RecoveryCandidate {
                    run_id,
                    parent_run_id,
                    conversation_id,
                    assistant_message_id,
                    model_id: String::new(),
                    last_tool_name: None,
                    had_in_progress_tool: false,
                });
            }
        }

        let mut recovered: Vec<InterruptedRunInfo> = Vec::with_capacity(candidates.len());

        for mut candidate in candidates {
            // Check latest tool trace event for this run if tool state wasn't already flagged.
            if !candidate.had_in_progress_tool {
                let latest_tool_event: Option<(String, String)> = tx
                    .query_row(
                        "SELECT event, summary FROM run_trace
                         WHERE run_id = ?1
                           AND event IN ('tool_start', 'tool_done', 'tool_error', 'tool_interrupted')
                         ORDER BY id DESC LIMIT 1",
                        params![candidate.run_id],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                    )
                    .optional()
                    .db()?;
                if let Some((ev_name, summary)) = latest_tool_event {
                    if ev_name == "tool_start" {
                        candidate.had_in_progress_tool = true;
                        if candidate.last_tool_name.is_none() {
                            let parsed_name = summary
                                .strip_prefix("tool=")
                                .and_then(|rest| rest.split_whitespace().next())
                                .filter(|s| !s.is_empty())
                                .map(ToString::to_string);
                            candidate.last_tool_name = parsed_name;
                        }
                    }
                }
            }

            let max_seq: i64 = tx
                .query_row(
                    "SELECT COALESCE(MAX(seq), 0) FROM run_trace WHERE run_id = ?1",
                    params![candidate.run_id],
                    |row| row.get(0),
                )
                .db()?;
            let mut next_seq = max_seq.saturating_add(1);

            if candidate.had_in_progress_tool {
                let tool_label = match candidate.last_tool_name.as_deref() {
                    Some(name) => name,
                    None => "unknown_tool",
                };
                tx.execute(
                    "INSERT INTO run_trace (
                        run_id, parent_run_id, conversation_id, seq, ts, phase,
                        turn, attempt, step, role, event, error_code, summary
                     ) VALUES (?1, ?2, ?3, ?4, ?5, 'interrupted', 0, 0, 0, 'assistant', 'tool_interrupted', 'RUN-057', ?6)",
                    params![
                        candidate.run_id,
                        candidate.parent_run_id,
                        candidate.conversation_id,
                        next_seq,
                        now,
                        format!(
                            "tool={tool_label} outcome=unknown (process terminated before tool completion)"
                        ),
                    ],
                )
                .db()?;
                next_seq = next_seq.saturating_add(1);
            }

            tx.execute(
                "INSERT INTO run_trace (
                    run_id, parent_run_id, conversation_id, seq, ts, phase,
                    turn, attempt, step, role, event, error_code, summary
                 ) VALUES (?1, ?2, ?3, ?4, ?5, 'interrupted', 0, 0, 0, 'assistant', 'run_interrupted', 'RUN-056', ?6)",
                params![
                    candidate.run_id,
                    candidate.parent_run_id,
                    candidate.conversation_id,
                    next_seq,
                    now,
                    "Run interrupted by process restart before completion; partial output preserved",
                ],
            )
            .db()?;

            let updated_tool_status: Option<&str> = if candidate.had_in_progress_tool {
                Some("interrupted_unknown")
            } else {
                None
            };

            tx.execute(
                "INSERT INTO runs (
                    run_id, parent_run_id, conversation_id, assistant_message_id,
                    model_id, phase, last_tool_name, last_tool_status, started_at, updated_at, ended_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, 'interrupted', ?6, ?7, ?8, ?8, ?8)
                 ON CONFLICT(run_id) DO UPDATE SET
                    phase = 'interrupted',
                    last_tool_name = COALESCE(excluded.last_tool_name, runs.last_tool_name),
                    last_tool_status = COALESCE(excluded.last_tool_status, runs.last_tool_status),
                    updated_at = excluded.updated_at,
                    ended_at = excluded.ended_at",
                params![
                    candidate.run_id,
                    candidate.parent_run_id,
                    candidate.conversation_id,
                    candidate.assistant_message_id,
                    candidate.model_id,
                    candidate.last_tool_name,
                    updated_tool_status,
                    now,
                ],
            )
            .db()?;

            recovered.push(InterruptedRunInfo {
                run_id: candidate.run_id,
                conversation_id: candidate.conversation_id,
                message_id: candidate.assistant_message_id,
                last_tool_name: candidate.last_tool_name,
                had_in_progress_tool: candidate.had_in_progress_tool,
                interrupted_at: now.clone(),
            });
        }

        tx.commit().db()?;
        Ok(recovered)
    }

    pub fn count_in_progress_runs(&self) -> AppResult<usize> {
        let conn = self.lock_conn()?;
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM (
                    SELECT run_id FROM runs
                    WHERE phase NOT IN ('completed', 'cancelled', 'failed', 'interrupted')
                    UNION
                    SELECT rt.run_id FROM run_trace rt
                    INNER JOIN (
                        SELECT run_id, MAX(id) AS max_id
                        FROM run_trace
                        WHERE run_id IN (SELECT DISTINCT run_id FROM run_trace WHERE event = 'run_start')
                        GROUP BY run_id
                    ) latest ON rt.id = latest.max_id
                    WHERE rt.phase NOT IN ('completed', 'cancelled', 'failed', 'interrupted')
                )",
                [],
                |row| row.get(0),
            )
            .db()?;
        Ok(count.max(0) as usize)
    }

    pub fn list_interrupted_runs(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<InterruptedRunInfo>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT r.run_id, r.conversation_id, r.assistant_message_id,
                        r.last_tool_name, r.last_tool_status, COALESCE(r.ended_at, r.updated_at)
                 FROM runs r
                 INNER JOIN message_nodes m ON m.id = r.assistant_message_id
                 WHERE r.conversation_id = ?1
                   AND r.phase = 'interrupted'
                   AND r.parent_run_id IS NULL
                   AND m.children_ids_json = '[]'
                 ORDER BY r.updated_at DESC",
            )
            .db()?;
        let rows = stmt
            .query_map(params![conversation_id], |row| {
                let last_tool_status: Option<String> = row.get(4)?;
                let had_in_progress_tool = matches!(
                    last_tool_status.as_deref(),
                    Some("interrupted_unknown") | Some("in_progress")
                );
                Ok(InterruptedRunInfo {
                    run_id: row.get(0)?,
                    conversation_id: row.get(1)?,
                    message_id: row.get(2)?,
                    last_tool_name: row.get(3)?,
                    had_in_progress_tool,
                    interrupted_at: row.get(5)?,
                })
            })
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.db()?);
        }
        Ok(out)
    }
}

fn row_to_trace(row: &Row<'_>) -> rusqlite::Result<RunTraceEvent> {
    let seq: i64 = row.get(3)?;
    let turn: i64 = row.get(6)?;
    let attempt: i64 = row.get(7)?;
    let step: i64 = row.get(8)?;
    Ok(RunTraceEvent {
        run_id: row.get(0)?,
        parent_run_id: row.get(1)?,
        conversation_id: row.get(2)?,
        seq: seq.max(0) as u64,
        ts: row.get(4)?,
        phase: row.get(5)?,
        turn: turn.max(0) as u32,
        attempt: attempt.max(0) as u32,
        step: step.max(0) as u32,
        role: row.get(9)?,
        event: row.get(10)?,
        error_code: row.get(11)?,
        summary: row.get(12)?,
    })
}

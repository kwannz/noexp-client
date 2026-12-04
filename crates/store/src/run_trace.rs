//! 职责：管理按运行单调递增轨迹日志（`run_trace`）、运行阶段表（`runs`）与崩溃中断恢复（`R5`）。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo` 与 `kernel::{InterruptedRunInfo, RunPhase, RunTraceEvent}`。
//! 核心不变量/约束：单运行 `seq` 通过 `RETURNING seq` 保证严格单调递增；轨迹保留最近 30 天；崩溃中断一律标为终态 `interrupted` 并保留部分输出。

use std::collections::HashSet;

use chrono::{Duration, Utc};
use kernel::{AppResult, InterruptedRunInfo, RunPhase, RunTraceEvent};
use rusqlite::{params, Connection, Row};

use crate::repo::{now_iso, opt_trimmed, query_opt, query_vec, ts_or_now, RowExt};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

pub const RUN_TRACE_RETENTION_DAYS: i64 = 30;

const TRACE_COLS: &str = "run_id, parent_run_id, conversation_id, seq, ts, phase, turn, attempt, step, role, event, error_code, summary";

fn phase_str(phase: RunPhase) -> &'static str {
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

fn map_trace(row: &Row<'_>) -> AppResult<RunTraceEvent> {
    Ok(RunTraceEvent {
        run_id: row.col(0)?,
        parent_run_id: row.col(1)?,
        conversation_id: row.col(2)?,
        seq: row.col::<i64>(3)?.max(0) as u64,
        ts: row.col(4)?,
        phase: row.col(5)?,
        turn: row.u32_col(6)?,
        attempt: row.u32_col(7)?,
        step: row.u32_col(8)?,
        role: row.col(9)?,
        event: row.col(10)?,
        error_code: row.col(11)?,
        summary: row.col(12)?,
    })
}

fn insert_run_trace(conn: &Connection, event: &RunTraceEvent) -> AppResult<i64> {
    let now = now_iso();
    conn.query_row(
        "INSERT INTO run_trace (
             run_id, parent_run_id, conversation_id, seq, ts, phase,
             turn, attempt, step, role, event, error_code, summary
         ) VALUES (
             ?1, ?2, ?3, (SELECT COALESCE(MAX(seq), 0) + 1 FROM run_trace WHERE run_id = ?1),
             ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12
         ) RETURNING seq",
        params![
            event.run_id,
            event.parent_run_id,
            event.conversation_id,
            ts_or_now(&event.ts, &now),
            event.phase,
            event.turn,
            event.attempt,
            event.step,
            event.role,
            event.event,
            event.error_code,
            event.summary,
        ],
        |r| r.get(0),
    )
    .db()
}

impl SqliteStore {
    pub fn append_run_trace(&self, event: &RunTraceEvent) -> AppResult<()> {
        self.with_conn(|conn| {
            if insert_run_trace(conn, event)? == 1 {
                let cutoff = (Utc::now() - Duration::days(RUN_TRACE_RETENTION_DAYS)).to_rfc3339();
                let pruned = conn.execute("DELETE FROM run_trace WHERE ts < ?1", params![cutoff]).db()?;
                if pruned > 0 {
                    tracing::debug!(code = "STO-019", pruned, cutoff = %cutoff, "Pruned expired run_trace rows older than 30 days");
                }
            }
            Ok(())
        })
    }

    pub fn list_run_trace(
        &self,
        run_id: Option<&str>,
        conversation_id: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<RunTraceEvent>> {
        let cap = limit.clamp(1, 2000) as i64;
        self.with_conn(|c| {
            let mut events = if let Some(rid) = opt_trimmed(run_id) {
                let sql = format!("SELECT {TRACE_COLS} FROM run_trace WHERE run_id = ?1 OR parent_run_id = ?1 ORDER BY id ASC LIMIT ?2");
                query_vec(c, &sql, params![rid, cap], map_trace)?
            } else if let Some(cid) = opt_trimmed(conversation_id) {
                let sql = format!("SELECT {TRACE_COLS} FROM (SELECT id, {TRACE_COLS} FROM run_trace WHERE conversation_id = ?1 ORDER BY id DESC LIMIT ?2) ORDER BY id ASC");
                query_vec(c, &sql, params![cid, cap], map_trace)?
            } else {
                let sql = format!("SELECT {TRACE_COLS} FROM (SELECT id, {TRACE_COLS} FROM run_trace ORDER BY id DESC LIMIT ?1) ORDER BY id ASC");
                query_vec(c, &sql, params![cap], map_trace)?
            };
            events.shrink_to_fit();
            Ok(events)
        })
    }

    pub fn upsert_run_state(
        &self,
        run_id: &str,
        parent_run_id: Option<&str>,
        conversation_id: &str,
        assistant_message_id: &str,
        model_id: &str,
        phase: RunPhase,
    ) -> AppResult<()> {
        self.in_tx(|tx| {
            let now = now_iso();
            let ended_at = phase.is_terminal().then_some(now.as_str());
            tx.execute(
                "INSERT INTO runs (run_id, parent_run_id, conversation_id, assistant_message_id, model_id, phase, started_at, updated_at, ended_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8)
                 ON CONFLICT(run_id) DO UPDATE SET
                    phase = excluded.phase, updated_at = excluded.updated_at,
                    ended_at = COALESCE(runs.ended_at, excluded.ended_at)
                 WHERE runs.phase NOT IN ('completed', 'cancelled', 'failed', 'interrupted')",
                params![run_id, parent_run_id, conversation_id, assistant_message_id, model_id, phase_str(phase), now, ended_at],
            )
            .db()?;
            if phase.is_terminal() {
                let restored = tx
                    .execute(
                        "UPDATE queued_messages SET status = 'pending', dispatched_run_id = NULL, updated_at = ?1
                         WHERE dispatched_run_id = ?2 AND status = 'awaiting_confirmation'",
                        params![now, run_id],
                    )
                    .db()?;
                if restored > 0 {
                    tx.execute(
                        "INSERT INTO conversation_queue_state (conversation_id, paused, pause_reason, updated_at)
                         VALUES (?1, 1, 'input_delivery_unconfirmed', ?2)
                         ON CONFLICT(conversation_id) DO UPDATE SET paused = 1, pause_reason = excluded.pause_reason, updated_at = excluded.updated_at",
                        params![conversation_id, now],
                    )
                    .db()?;
                }
            }
            Ok(())
        })
    }

    pub fn recover_interrupted_runs(&self) -> AppResult<Vec<InterruptedRunInfo>> {
        self.in_tx(|tx| {
            let now = now_iso();
            let mut seen = HashSet::new();
            let mut candidates = query_vec(
                tx,
                "SELECT run_id, parent_run_id, conversation_id, assistant_message_id, model_id, last_tool_name, last_tool_status
                 FROM runs WHERE phase NOT IN ('completed', 'cancelled', 'failed', 'interrupted') ORDER BY started_at ASC",
                [],
                |r| {
                    let rid: String = r.col(0)?;
                    seen.insert(rid.clone());
                    let tool_in_prog = r.col::<Option<String>>(6)?.as_deref() == Some("in_progress");
                    Ok((rid, r.col::<Option<String>>(1)?, r.col::<String>(2)?, r.col::<String>(3)?, r.col::<String>(4)?, r.col::<Option<String>>(5)?, tool_in_prog))
                },
            )?;

            let trace_only = query_vec(
                tx,
                "SELECT rt.run_id, rt.parent_run_id, rt.conversation_id FROM run_trace rt
                 INNER JOIN (
                     SELECT run_id, MAX(id) AS max_id FROM run_trace
                     WHERE run_id IN (SELECT DISTINCT run_id FROM run_trace WHERE event = 'run_start') GROUP BY run_id
                 ) latest ON rt.id = latest.max_id
                 WHERE rt.phase NOT IN ('completed', 'cancelled', 'failed', 'interrupted') ORDER BY rt.id ASC",
                [],
                |r| Ok((r.col::<String>(0)?, r.col::<Option<String>>(1)?, r.col::<String>(2)?)),
            )?;
            for (rid, pid, cid) in trace_only {
                if seen.insert(rid.clone()) {
                    let msg_id = query_opt(
                        tx,
                        "SELECT id FROM message_nodes WHERE conversation_id = ?1 AND role = 'assistant' ORDER BY rowid DESC LIMIT 1",
                        params![cid],
                        |r| r.col::<String>(0),
                    )?
                    .unwrap_or_else(String::new);
                    candidates.push((rid, pid, cid, msg_id, String::new(), None, false));
                }
            }

            let mut recovered = Vec::with_capacity(candidates.len());
            for (run_id, parent_run_id, conv_id, msg_id, model_id, mut last_tool, mut tool_in_prog) in candidates {
                if !tool_in_prog {
                    if let Some((ev, summary)) = query_opt(
                        tx,
                        "SELECT event, summary FROM run_trace WHERE run_id = ?1 AND event IN ('tool_start', 'tool_done', 'tool_error', 'tool_interrupted') ORDER BY id DESC LIMIT 1",
                        params![run_id],
                        |r| Ok((r.col::<String>(0)?, r.col::<String>(1)?)),
                    )? {
                        if ev == "tool_start" {
                            tool_in_prog = true;
                            if last_tool.is_none() {
                                last_tool = summary
                                    .strip_prefix("tool=")
                                    .and_then(|s| s.split_whitespace().next())
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_owned);
                            }
                        }
                    }
                }

                let interruption = RunTraceEvent {
                    run_id: run_id.clone(),
                    parent_run_id: parent_run_id.clone(),
                    conversation_id: conv_id.clone(),
                    seq: 0,
                    ts: now.clone(),
                    phase: "interrupted".into(),
                    turn: 0,
                    attempt: 0,
                    step: 0,
                    role: Some("assistant".into()),
                    event: "run_interrupted".into(),
                    error_code: Some("RUN-056".into()),
                    summary: "Run interrupted by process restart before completion; partial output preserved".into(),
                };
                if tool_in_prog {
                    let label = last_tool.as_deref().unwrap_or("unknown_tool");
                    insert_run_trace(tx, &RunTraceEvent {
                        event: "tool_interrupted".into(),
                        error_code: Some("RUN-066".into()),
                        summary: format!("tool={label} outcome=unknown (process terminated before tool completion)"),
                        ..interruption.clone()
                    })?;
                }
                insert_run_trace(tx, &interruption)?;

                tx.execute(
                    "INSERT INTO runs (run_id, parent_run_id, conversation_id, assistant_message_id, model_id, phase, last_tool_name, last_tool_status, started_at, updated_at, ended_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'interrupted', ?6, ?7, ?8, ?8, ?8)
                     ON CONFLICT(run_id) DO UPDATE SET
                        phase = 'interrupted',
                        last_tool_name = COALESCE(excluded.last_tool_name, runs.last_tool_name),
                        last_tool_status = COALESCE(excluded.last_tool_status, runs.last_tool_status),
                        updated_at = excluded.updated_at, ended_at = excluded.ended_at",
                    params![run_id, parent_run_id, conv_id, msg_id, model_id, last_tool, tool_in_prog.then_some("interrupted_unknown"), now],
                )
                .db()?;
                recovered.push(InterruptedRunInfo {
                    run_id,
                    conversation_id: conv_id,
                    message_id: msg_id,
                    last_tool_name: last_tool,
                    had_in_progress_tool: tool_in_prog,
                    interrupted_at: now.clone(),
                });
            }
            Ok(recovered)
        })
    }

    pub fn count_in_progress_runs(&self) -> AppResult<usize> {
        self.with_conn(|c| {
            let count: i64 = c
                .query_row(
                    "SELECT COUNT(*) FROM (
                        SELECT run_id FROM runs WHERE phase NOT IN ('completed', 'cancelled', 'failed', 'interrupted')
                        UNION
                        SELECT rt.run_id FROM run_trace rt INNER JOIN (
                            SELECT run_id, MAX(id) AS max_id FROM run_trace
                            WHERE run_id IN (SELECT DISTINCT run_id FROM run_trace WHERE event = 'run_start') GROUP BY run_id
                        ) latest ON rt.id = latest.max_id
                        WHERE rt.phase NOT IN ('completed', 'cancelled', 'failed', 'interrupted')
                    )",
                    [],
                    |r| r.get(0),
                )
                .db()?;
            Ok(count.max(0) as usize)
        })
    }

    pub fn list_interrupted_runs(
        &self,
        conversation_id: &str,
    ) -> AppResult<Vec<InterruptedRunInfo>> {
        self.with_conn(|c| {
            query_vec(
                c,
                "SELECT r.run_id, r.conversation_id, r.assistant_message_id, r.last_tool_name, r.last_tool_status, COALESCE(r.ended_at, r.updated_at)
                 FROM runs r INNER JOIN message_nodes m ON m.id = r.assistant_message_id
                 WHERE r.conversation_id = ?1 AND r.phase = 'interrupted' AND r.parent_run_id IS NULL AND m.children_ids_json = '[]'
                 ORDER BY r.updated_at DESC",
                params![conversation_id],
                |r| {
                    let st: Option<String> = r.col(4)?;
                    Ok(InterruptedRunInfo {
                        run_id: r.col(0)?,
                        conversation_id: r.col(1)?,
                        message_id: r.col(2)?,
                        last_tool_name: r.col(3)?,
                        had_in_progress_tool: matches!(st.as_deref(), Some("interrupted_unknown" | "in_progress")),
                        interrupted_at: r.col(5)?,
                    })
                },
            )
        })
    }
}

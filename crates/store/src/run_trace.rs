use chrono::{Duration, Utc};
use rusqlite::{params, Row};

use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppResult, RunTraceEvent};

/// Section 7.2 / 7.4: Run trace records are retained for 30 days.
pub const RUN_TRACE_RETENTION_DAYS: i64 = 30;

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

    pub fn prune_run_trace_before(&self, cutoff_rfc3339: &str) -> AppResult<usize> {
        let conn = self.lock_conn()?;
        let deleted = conn
            .execute("DELETE FROM run_trace WHERE ts < ?1", params![cutoff_rfc3339])
            .db()?;
        Ok(deleted)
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

//! SQLite persistence for persistent Schedule Jobs and Schedule Run Records.

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Row};
use uuid::Uuid;

use crate::json_column::decode_or;
use crate::schedule_versions::{record_version, ScheduleDefinition};
use crate::skills::normalize_tags;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;
use kernel::{AppError, AppResult, ScheduleJob, ScheduleTrigger};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleRunRecord {
    pub id: String,
    pub job_id: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub run_id: Option<String>,
    pub status: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub error_code: Option<String>,
    pub started_at: String,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub finished_at: Option<String>,
    #[serde(default)]
    pub duration_ms: u32,
}

impl SqliteStore {
    pub fn list_schedule_jobs(&self) -> AppResult<Vec<ScheduleJob>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, prompt, skill_id, role_id, conversation_id, model, trigger_json,
                        enabled, tags_json, next_run_at, last_run_at, last_status, run_count, updated_at,
                        timeout_secs
                 FROM schedule_jobs
                 ORDER BY updated_at DESC, id ASC",
            )
            .db()?;
        let rows = stmt.query_map([], row_to_schedule_job).db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.db()?);
        }
        Ok(out)
    }

    pub fn get_schedule_job(&self, job_id: &str) -> AppResult<ScheduleJob> {
        let conn = self.lock_conn()?;
        Self::read_schedule_job(&conn, job_id)
    }

    pub(crate) fn read_schedule_job(conn: &Connection, job_id: &str) -> AppResult<ScheduleJob> {
        conn.query_row(
            "SELECT id, name, prompt, skill_id, role_id, conversation_id, model, trigger_json,
                    enabled, tags_json, next_run_at, last_run_at, last_status, run_count, updated_at,
                    timeout_secs
             FROM schedule_jobs WHERE id = ?1",
            params![job_id],
            row_to_schedule_job,
        )
        .optional()
        .db()?
        .ok_or_else(|| AppError::NotFound(format!("Schedule job not found: {job_id}")))
    }

    pub fn save_schedule_job(&self, job: &ScheduleJob) -> AppResult<ScheduleJob> {
        let name = job.name.trim();
        if name.is_empty() || job.prompt.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Schedule job name and prompt cannot be empty".to_string(),
            ));
        }
        let model = job.model.as_deref().map(str::trim);
        if let Some(selected) = model {
            self.require_offered_model(selected)?;
        }
        if job.timeout_secs == Some(0) {
            return Err(AppError::InvalidInput(
                "Schedule job timeout_secs must be at least 1 second".to_string(),
            ));
        }
        let id = if job.id.trim().is_empty() {
            format!("job-{}", Uuid::new_v4().simple())
        } else {
            job.id.trim().to_string()
        };
        let now = Utc::now().to_rfc3339();
        let trigger_json = serde_json::to_string(&job.trigger)?;
        let tags_json = serde_json::to_string(&normalize_tags(&job.tags))?;

        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        tx.execute(
            "INSERT INTO schedule_jobs (
                id, name, prompt, skill_id, role_id, conversation_id, model, trigger_json,
                enabled, tags_json, next_run_at, last_run_at, last_status, run_count, updated_at,
                timeout_secs
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                prompt = excluded.prompt,
                skill_id = excluded.skill_id,
                role_id = excluded.role_id,
                conversation_id = excluded.conversation_id,
                model = excluded.model,
                trigger_json = excluded.trigger_json,
                enabled = excluded.enabled,
                tags_json = excluded.tags_json,
                next_run_at = excluded.next_run_at,
                last_run_at = excluded.last_run_at,
                last_status = excluded.last_status,
                run_count = excluded.run_count,
                updated_at = excluded.updated_at,
                timeout_secs = excluded.timeout_secs",
            params![
                id,
                name,
                job.prompt,
                job.skill_id.as_deref(),
                job.role_id.as_deref(),
                job.conversation_id.as_deref(),
                model,
                trigger_json,
                if job.enabled { 1 } else { 0 },
                tags_json,
                job.next_run_at.as_deref(),
                job.last_run_at.as_deref(),
                job.last_status.as_deref(),
                i64::from(job.run_count),
                now,
                job.timeout_secs.map(i64::from),
            ],
        )
        .db()?;
        let saved = Self::read_schedule_job(&tx, &id)?;
        // CREAO-16: a change to the reusable definition becomes the job's next version; switching
        // the job on or off, or saving it unchanged, does not.
        record_version(
            &tx,
            &id,
            &ScheduleDefinition::of(&saved),
            &saved.updated_at,
            true,
        )?;
        tx.commit().db()?;
        Ok(saved)
    }

    pub fn delete_schedule_job(&self, job_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn
            .execute("DELETE FROM schedule_jobs WHERE id = ?1", params![job_id])
            .db()?;
        Ok(affected > 0)
    }

    /// Records a finished run on the job `original` (the job as the run loaded it): status, time
    /// and count always; the run's conversation only if the job still points where it did; the
    /// next trigger (and turning a one-off job off) only if the switch and trigger are unchanged.
    /// Name, prompt and the rest of an edit saved during the run are left alone (CREAO-10). A job
    /// deleted during the run stays deleted.
    pub fn finish_schedule_job(
        &self,
        original: &ScheduleJob,
        conversation_id: Option<&str>,
        status: &str,
        finished_at: &str,
        next_run_at: Option<&str>,
    ) -> AppResult<()> {
        let trigger_json = serde_json::to_string(&original.trigger)?;
        let is_once = matches!(original.trigger, ScheduleTrigger::Once { .. });
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        // The stored trigger is compared as decoded, the way the run read it, so text that is not
        // the canonical serialization (key order, whitespace, unknown keys, or a value read as the
        // STO-021 fallback) still counts as unchanged; the row is then rewritten canonically.
        let stored: Option<(i64, String)> = tx
            .query_row(
                "SELECT enabled, trigger_json FROM schedule_jobs WHERE id = ?1",
                params![original.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .db()?;
        let Some((enabled_i, stored_trigger)) = stored else {
            return Ok(());
        };
        let decoded = decode_stored_trigger(&stored_trigger);
        let unchanged = (enabled_i != 0) == original.enabled && decoded == original.trigger;
        tx.execute(
            "UPDATE schedule_jobs SET
                conversation_id = CASE WHEN ?3 IS NOT NULL AND conversation_id IS ?2 THEN ?3
                                       ELSE conversation_id END,
                next_run_at = CASE WHEN ?4 THEN ?7 ELSE next_run_at END,
                trigger_json = CASE WHEN ?4 THEN ?5 ELSE trigger_json END,
                enabled = CASE WHEN ?4 AND ?6 THEN 0 ELSE enabled END,
                last_run_at = ?8, last_status = ?9, run_count = run_count + 1, updated_at = ?10
             WHERE id = ?1",
            params![
                original.id,
                original.conversation_id.as_deref(),
                conversation_id,
                unchanged,
                trigger_json,
                is_once,
                next_run_at,
                finished_at,
                status,
                Utc::now().to_rfc3339(),
            ],
        )
        .db()?;
        tx.commit().db()?;
        Ok(())
    }

    pub fn save_schedule_run(&self, record: &ScheduleRunRecord) -> AppResult<ScheduleRunRecord> {
        let id = if record.id.trim().is_empty() {
            format!("srun-{}", Uuid::new_v4().simple())
        } else {
            record.id.trim().to_string()
        };
        let started_at = if record.started_at.trim().is_empty() {
            Utc::now().to_rfc3339()
        } else {
            record.started_at.clone()
        };
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO schedule_runs (
                id, job_id, run_id, status, summary, error_code, started_at, finished_at, duration_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                run_id = excluded.run_id,
                status = excluded.status,
                summary = excluded.summary,
                error_code = excluded.error_code,
                finished_at = excluded.finished_at,
                duration_ms = excluded.duration_ms",
            params![
                id,
                record.job_id,
                record.run_id.as_deref(),
                record.status,
                record.summary,
                record.error_code.as_deref(),
                started_at,
                record.finished_at.as_deref(),
                i64::from(record.duration_ms),
            ],
        )
        .db()?;
        let mut saved = record.clone();
        saved.id = id;
        saved.started_at = started_at;
        Ok(saved)
    }

    pub fn list_schedule_runs(
        &self,
        job_id: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<ScheduleRunRecord>> {
        let cap = limit.clamp(1, 500) as i64;
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, job_id, run_id, status, summary, error_code, started_at, finished_at, duration_ms
                 FROM schedule_runs
                 WHERE (?1 IS NULL OR job_id = ?1)
                 ORDER BY started_at DESC
                 LIMIT ?2",
            )
            .db()?;
        let rows = stmt
            .query_map(params![job_id, cap], |r| {
                let dur: i64 = r.get(8)?;
                Ok(ScheduleRunRecord {
                    id: r.get(0)?,
                    job_id: r.get(1)?,
                    run_id: r.get(2)?,
                    status: r.get(3)?,
                    summary: r.get(4)?,
                    error_code: r.get(5)?,
                    started_at: r.get(6)?,
                    finished_at: r.get(7)?,
                    duration_ms: u32::try_from(dur.max(0)).unwrap_or(0),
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

/// Decodes a stored `trigger_json`, falling back to an hourly interval when the text cannot be
/// read (STO-021). Loading a job and finishing its run both go through here, so a run whose
/// trigger fell back still counts as unchanged when it finishes (CREAO-10).
pub(crate) fn decode_stored_trigger(raw: &str) -> ScheduleTrigger {
    decode_or(raw, "schedule_jobs.trigger_json", || {
        ScheduleTrigger::Interval { secs: 3600 }
    })
}

fn row_to_schedule_job(row: &Row<'_>) -> rusqlite::Result<ScheduleJob> {
    let trigger_raw: String = row.get(7)?;
    let trigger = decode_stored_trigger(&trigger_raw);
    let enabled_i: i64 = row.get(8)?;
    let tags_raw: String = row.get(9)?;
    let count_i: i64 = row.get(13)?;
    let timeout_i: Option<i64> = row.get(15)?;
    let timeout_secs = match timeout_i {
        Some(v) => match u32::try_from(v) {
            Ok(secs @ 1..=u32::MAX) => Some(secs),
            Ok(0) | Err(_) => None,
        },
        None => None,
    };
    Ok(ScheduleJob {
        id: row.get(0)?,
        name: row.get(1)?,
        prompt: row.get(2)?,
        skill_id: row.get(3)?,
        role_id: row.get(4)?,
        conversation_id: row.get(5)?,
        model: row.get(6)?,
        timeout_secs,
        trigger,
        enabled: enabled_i != 0,
        tags: decode_or(&tags_raw, "schedule_jobs.tags_json", Vec::new),
        next_run_at: row.get(10)?,
        last_run_at: row.get(11)?,
        last_status: row.get(12)?,
        run_count: u32::try_from(count_i.max(0)).unwrap_or(0),
        updated_at: row.get(14)?,
    })
}

//! 职责：管理定时任务（`schedule_jobs`）与运行回执（`schedule_runs`）的 SQLite 持久化。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo::SqliteRepo`、`crate::schedule_versions` 与 `kernel::ScheduleJob`。
//! 核心不变量/约束：保存任务时同步记录可复用定义版本（`CREAO-16`）；结束运行时仅在开关与触发器未变时推进 `next_run_at`（`CREAO-10`）。

use kernel::{AppError, AppResult, ScheduleJob, ScheduleTrigger};
use rusqlite::{params, Connection, Row};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::json_column::decode_or;
use crate::repo::{
    id_or_new, now_iso, opt_trimmed, query_opt, query_vec, ts_or_now, RowExt, SqliteRepo,
};
use crate::schedule_versions::{record_version, ScheduleDefinition};
use crate::skills::normalize_tags;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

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

const JOB_REPO: SqliteRepo<ScheduleJob> = SqliteRepo {
    table: "schedule_jobs",
    pk: "id",
    cols: "id, name, prompt, skill_id, role_id, conversation_id, model, trigger_json, enabled, tags_json, next_run_at, last_run_at, last_status, run_count, updated_at, timeout_secs",
    order_by: "updated_at DESC, id ASC",
    label: "Schedule job",
    map: map_schedule_job,
};

pub(crate) fn decode_stored_trigger(raw: &str) -> ScheduleTrigger {
    decode_or(raw, "schedule_jobs.trigger_json", || {
        ScheduleTrigger::Interval { secs: 3600 }
    })
}

fn map_schedule_job(row: &Row<'_>) -> AppResult<ScheduleJob> {
    let timeout_secs = row.opt_u32_col(15)?.filter(|&s| s >= 1);
    Ok(ScheduleJob {
        id: row.col(0)?,
        name: row.col(1)?,
        prompt: row.col(2)?,
        skill_id: row.col(3)?,
        role_id: row.col(4)?,
        conversation_id: row.col(5)?,
        model: row.col(6)?,
        timeout_secs,
        trigger: decode_stored_trigger(&row.col::<String>(7)?),
        enabled: row.bool_col(8)?,
        tags: decode_or(&row.col::<String>(9)?, "schedule_jobs.tags_json", Vec::new),
        next_run_at: row.col(10)?,
        last_run_at: row.col(11)?,
        last_status: row.col(12)?,
        run_count: row.u32_col(13)?,
        updated_at: row.col(14)?,
    })
}

impl SqliteStore {
    pub fn list_schedule_jobs(&self) -> AppResult<Vec<ScheduleJob>> {
        self.with_conn(|c| JOB_REPO.list(c))
    }

    pub fn get_schedule_job(&self, job_id: &str) -> AppResult<ScheduleJob> {
        self.with_conn(|c| Self::read_schedule_job(c, job_id))
    }

    pub(crate) fn read_schedule_job(conn: &Connection, job_id: &str) -> AppResult<ScheduleJob> {
        JOB_REPO.get(conn, job_id)
    }

    pub fn save_schedule_job(&self, job: &ScheduleJob) -> AppResult<ScheduleJob> {
        let name = job.name.trim();
        if name.is_empty() || job.prompt.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "Schedule job name and prompt cannot be empty".into(),
            ));
        }
        let model = opt_trimmed(job.model.as_deref());
        if let Some(selected) = model {
            self.require_offered_model(selected)?;
        }
        if job.timeout_secs == Some(0) {
            return Err(AppError::InvalidInput(
                "Schedule job timeout_secs must be at least 1 second".into(),
            ));
        }
        let id = id_or_new(&job.id, "job-");
        let now = now_iso();
        let trigger_json = serde_json::to_string(&job.trigger)?;
        let tags_json = serde_json::to_string(&normalize_tags(&job.tags))?;

        self.in_tx(|tx| {
            tx.execute(
                "INSERT INTO schedule_jobs (
                    id, name, prompt, skill_id, role_id, conversation_id, model, trigger_json,
                    enabled, tags_json, next_run_at, last_run_at, last_status, run_count, updated_at, timeout_secs
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name, prompt = excluded.prompt, skill_id = excluded.skill_id,
                    role_id = excluded.role_id, conversation_id = excluded.conversation_id, model = excluded.model,
                    trigger_json = excluded.trigger_json, enabled = excluded.enabled, tags_json = excluded.tags_json,
                    next_run_at = excluded.next_run_at, last_run_at = excluded.last_run_at,
                    last_status = excluded.last_status, run_count = excluded.run_count,
                    updated_at = excluded.updated_at, timeout_secs = excluded.timeout_secs",
                params![
                    id, name, job.prompt, job.skill_id.as_deref(), job.role_id.as_deref(),
                    job.conversation_id.as_deref(), model, trigger_json, i64::from(job.enabled),
                    tags_json, job.next_run_at.as_deref(), job.last_run_at.as_deref(),
                    job.last_status.as_deref(), i64::from(job.run_count), now, job.timeout_secs.map(i64::from),
                ],
            )
            .db()?;
            let saved = Self::read_schedule_job(tx, &id)?;
            record_version(tx, &id, &ScheduleDefinition::of(&saved), &saved.updated_at, true)?;
            Ok(saved)
        })
    }

    pub fn delete_schedule_job(&self, job_id: &str) -> AppResult<bool> {
        self.with_conn(|c| JOB_REPO.delete(c, job_id))
    }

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
        self.in_tx(|tx| {
            let Some((enabled, stored_trigger)) = query_opt(
                tx,
                "SELECT enabled, trigger_json FROM schedule_jobs WHERE id = ?1",
                params![original.id],
                |r| Ok((r.bool_col(0)?, r.col::<String>(1)?)),
            )?
            else {
                return Ok(());
            };
            let unchanged = enabled == original.enabled && decode_stored_trigger(&stored_trigger) == original.trigger;
            tx.execute(
                "UPDATE schedule_jobs SET
                    conversation_id = CASE WHEN ?3 IS NOT NULL AND conversation_id IS ?2 THEN ?3 ELSE conversation_id END,
                    next_run_at = CASE WHEN ?4 THEN ?7 ELSE next_run_at END,
                    trigger_json = CASE WHEN ?4 THEN ?5 ELSE trigger_json END,
                    enabled = CASE WHEN ?4 AND ?6 THEN 0 ELSE enabled END,
                    last_run_at = ?8, last_status = ?9, run_count = run_count + 1, updated_at = ?10
                 WHERE id = ?1",
                params![
                    original.id, original.conversation_id.as_deref(), conversation_id, unchanged,
                    trigger_json, is_once, next_run_at, finished_at, status, now_iso(),
                ],
            )
            .db()?;
            Ok(())
        })
    }

    pub fn save_schedule_run(&self, record: &ScheduleRunRecord) -> AppResult<ScheduleRunRecord> {
        let now = now_iso();
        let saved = ScheduleRunRecord {
            id: id_or_new(&record.id, "srun-"),
            started_at: ts_or_now(&record.started_at, &now),
            ..record.clone()
        };
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO schedule_runs (
                    id, job_id, run_id, status, summary, error_code, started_at, finished_at, duration_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(id) DO UPDATE SET
                    run_id = excluded.run_id, status = excluded.status, summary = excluded.summary,
                    error_code = excluded.error_code, finished_at = excluded.finished_at, duration_ms = excluded.duration_ms",
                params![
                    saved.id, saved.job_id, saved.run_id.as_deref(), saved.status, saved.summary,
                    saved.error_code.as_deref(), saved.started_at, saved.finished_at.as_deref(),
                    i64::from(saved.duration_ms),
                ],
            )
            .db()?;
            Ok(saved)
        })
    }

    pub fn list_schedule_runs(
        &self,
        job_id: Option<&str>,
        limit: usize,
    ) -> AppResult<Vec<ScheduleRunRecord>> {
        let cap = limit.clamp(1, 500) as i64;
        self.with_conn(|c| {
            query_vec(
                c,
                "SELECT id, job_id, run_id, status, summary, error_code, started_at, finished_at, duration_ms
                 FROM schedule_runs WHERE (?1 IS NULL OR job_id = ?1) ORDER BY started_at DESC LIMIT ?2",
                params![job_id, cap],
                |r| {
                    Ok(ScheduleRunRecord {
                        id: r.col(0)?,
                        job_id: r.col(1)?,
                        run_id: r.col(2)?,
                        status: r.col(3)?,
                        summary: r.col(4)?,
                        error_code: r.col(5)?,
                        started_at: r.col(6)?,
                        finished_at: r.col(7)?,
                        duration_ms: r.u32_col(8)?,
                    })
                },
            )
        })
    }
}

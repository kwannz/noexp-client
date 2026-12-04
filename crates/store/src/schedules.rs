//! 职责：管理定时任务（`schedule_jobs`）、运行回执（`schedule_runs`）与可复用定义版本历史（`schedule_versions`，`CREAO-16`）持久化。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo`、`crate::sqlite::require_offered` 与 `kernel::{ScheduleJob, ScheduleTrigger}`。
//! 核心不变量/约束：每个任务最多保留 20 个定义版本；结束运行时仅在开关与触发器未变时推进 `next_run_at`（`CREAO-10`）。

use kernel::{AppError, AppResult, ErrorClass, ScheduleJob, ScheduleTrigger};
use rusqlite::{params, Connection, Row};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::repo::{
    decode_or, id_or_new, normalize_tags, now_iso, opt_trimmed, query_one, query_opt, query_vec,
    ts_or_now, RowExt, SqliteRepo,
};
use crate::sqlite::{require_offered, SqliteStore};
use crate::DbResultExt;

const VERSION_LIMIT: u32 = 20;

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleDefinition {
    pub name: String,
    pub prompt: String,
    #[ts(optional = nullable)]
    pub skill_id: Option<String>,
    #[ts(optional = nullable)]
    pub role_id: Option<String>,
    #[ts(optional = nullable)]
    pub model: Option<String>,
    #[ts(optional = nullable)]
    pub timeout_secs: Option<u32>,
    pub trigger: ScheduleTrigger,
    pub tags: Vec<String>,
}

impl ScheduleDefinition {
    fn of(job: &ScheduleJob) -> Self {
        Self {
            name: job.name.clone(),
            prompt: job.prompt.clone(),
            skill_id: job.skill_id.clone(),
            role_id: job.role_id.clone(),
            model: job.model.clone(),
            timeout_secs: job.timeout_secs,
            trigger: job.trigger.clone(),
            tags: job.tags.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleVersion {
    pub revision: u32,
    pub saved_at: String,
    pub definition: ScheduleDefinition,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleVersionHistory {
    pub limit: u32,
    pub versions: Vec<ScheduleVersion>,
}

const JOB_REPO: SqliteRepo<ScheduleJob> = SqliteRepo {
    table: "schedule_jobs",
    pk: "id",
    cols: "id, name, prompt, skill_id, role_id, conversation_id, model, trigger_json, enabled, tags_json, next_run_at, last_run_at, last_status, run_count, updated_at, timeout_secs",
    order_by: "updated_at DESC, id ASC",
    label: "Schedule job",
    map: map_schedule_job,
};

fn decode_stored_trigger(raw: &str) -> ScheduleTrigger {
    decode_or(raw, "schedule_jobs.trigger_json", || {
        ScheduleTrigger::Interval { secs: 3600 }
    })
}

fn map_schedule_job(row: &Row<'_>) -> AppResult<ScheduleJob> {
    Ok(ScheduleJob {
        id: row.col(0)?,
        name: row.col(1)?,
        prompt: row.col(2)?,
        skill_id: row.col(3)?,
        role_id: row.col(4)?,
        conversation_id: row.col(5)?,
        model: row.col(6)?,
        timeout_secs: row.opt_u32_col(15)?.filter(|&s| s >= 1),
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

fn parse_def(job_id: &str, rev: u32, raw: &str) -> AppResult<ScheduleDefinition> {
    serde_json::from_str(raw).map_err(|err| {
        AppError::Storage(format!(
            "Version {rev} of scheduled job {job_id} cannot be read: {err}"
        ))
    })
}

fn record_version(
    conn: &Connection,
    job_id: &str,
    def: &ScheduleDefinition,
    saved_at: &str,
    only_if_changed: bool,
) -> AppResult<()> {
    let text = serde_json::to_string(def)?;
    let latest = query_opt(
        conn,
        "SELECT revision, definition FROM schedule_versions WHERE job_id = ?1 ORDER BY revision DESC LIMIT 1",
        params![job_id],
        |r| Ok((r.col::<u32>(0)?, r.col::<String>(1)?)),
    )?;
    if only_if_changed && latest.as_ref().is_some_and(|(_, stored)| *stored == text) {
        return Ok(());
    }
    let rev = latest.map_or(1, |(r, _)| r + 1);
    conn.execute(
        "INSERT INTO schedule_versions (job_id, revision, saved_at, definition) VALUES (?1, ?2, ?3, ?4)",
        params![job_id, rev, saved_at, text],
    )
    .db()?;
    conn.execute(
        "DELETE FROM schedule_versions WHERE job_id = ?1 AND revision <= ?2",
        params![job_id, i64::from(rev) - i64::from(VERSION_LIMIT)],
    )
    .db()
    .map(|_| ())
}

impl SqliteStore {
    pub fn list_schedule_jobs(&self) -> AppResult<Vec<ScheduleJob>> {
        self.with_conn(|c| JOB_REPO.list(c))
    }
    pub fn get_schedule_job(&self, job_id: &str) -> AppResult<ScheduleJob> {
        self.with_conn(|c| JOB_REPO.get(c, job_id))
    }
    pub fn delete_schedule_job(&self, job_id: &str) -> AppResult<bool> {
        self.with_conn(|c| JOB_REPO.delete(c, job_id))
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
        let (id, now) = (id_or_new(&job.id, "job-"), now_iso());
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
            let saved = JOB_REPO.get(tx, &id)?;
            record_version(tx, &id, &ScheduleDefinition::of(&saved), &saved.updated_at, true)?;
            Ok(saved)
        })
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
            let unchanged = enabled == original.enabled
                && decode_stored_trigger(&stored_trigger) == original.trigger;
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
            .db()
            .map(|_| ())
        })
    }

    pub fn save_schedule_run(&self, record: &ScheduleRunRecord) -> AppResult<ScheduleRunRecord> {
        let saved = ScheduleRunRecord {
            id: id_or_new(&record.id, "srun-"),
            started_at: ts_or_now(&record.started_at, &now_iso()),
            ..record.clone()
        };
        self.with_conn(|c| {
            c.execute(
                "INSERT INTO schedule_runs (id, job_id, run_id, status, summary, error_code, started_at, finished_at, duration_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(id) DO UPDATE SET
                    run_id = excluded.run_id, status = excluded.status, summary = excluded.summary,
                    error_code = excluded.error_code, finished_at = excluded.finished_at, duration_ms = excluded.duration_ms",
                params![
                    saved.id, saved.job_id, saved.run_id.as_deref(), saved.status, saved.summary,
                    saved.error_code.as_deref(), saved.started_at, saved.finished_at.as_deref(), i64::from(saved.duration_ms),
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

    pub fn list_schedule_versions(&self, job_id: &str) -> AppResult<ScheduleVersionHistory> {
        let versions = self.with_conn(|c| {
            query_vec(
                c,
                "SELECT revision, saved_at, definition FROM schedule_versions WHERE job_id = ?1 ORDER BY revision DESC",
                params![job_id],
                |r| {
                    let rev: u32 = r.col(0)?;
                    Ok(ScheduleVersion {
                        revision: rev,
                        saved_at: r.col(1)?,
                        definition: parse_def(job_id, rev, &r.col::<String>(2)?)?,
                    })
                },
            )
        })?;
        if versions.is_empty() {
            return Err(AppError::NotFound(format!(
                "Scheduled job {job_id} has no configuration history"
            )));
        }
        Ok(ScheduleVersionHistory {
            limit: VERSION_LIMIT,
            versions,
        })
    }

    pub fn restore_schedule_version(
        &self,
        job_id: &str,
        revision: u32,
        expected_revision: u32,
        next_run_at: impl FnOnce(&ScheduleTrigger) -> AppResult<Option<String>>,
    ) -> AppResult<ScheduleJob> {
        self.in_immediate_tx(|tx| {
            let current = JOB_REPO.get(tx, job_id)?;
            let latest: Option<u32> = tx
                .query_row(
                    "SELECT MAX(revision) FROM schedule_versions WHERE job_id = ?1",
                    params![job_id],
                    |r| r.get(0),
                )
                .db()?;
            if latest != Some(expected_revision) {
                return Err(AppError::coded(
                    "SCH-013",
                    ErrorClass::UserFixable,
                    format!("Scheduled job {job_id} changed after its versions were loaded; reload them and choose again. Nothing was restored."),
                ));
            }
            if revision == expected_revision {
                return Err(AppError::coded(
                    "SCH-014",
                    ErrorClass::UserFixable,
                    format!("Version {revision} is already the current configuration."),
                ));
            }
            let raw: String = query_one(
                tx,
                "SELECT definition FROM schedule_versions WHERE job_id = ?1 AND revision = ?2",
                params![job_id, revision],
                || format!("Version {revision} of scheduled job {job_id} is no longer kept"),
                |r| r.col(0),
            )?;
            let def = parse_def(job_id, revision, &raw)?;
            if let Some(model) = def.model.as_deref() {
                require_offered(tx, model)?;
            }
            let next = if !current.enabled {
                None
            } else if current.trigger == def.trigger {
                current.next_run_at.clone()
            } else {
                next_run_at(&def.trigger)?
            };
            let now = now_iso();
            tx.execute(
                "UPDATE schedule_jobs SET name = ?2, prompt = ?3, skill_id = ?4, role_id = ?5,
                        model = ?6, timeout_secs = ?7, trigger_json = ?8, tags_json = ?9,
                        next_run_at = ?10, updated_at = ?11 WHERE id = ?1",
                params![
                    job_id, def.name, def.prompt, def.skill_id, def.role_id, def.model,
                    def.timeout_secs.map(i64::from), serde_json::to_string(&def.trigger)?,
                    serde_json::to_string(&def.tags)?, next, now,
                ],
            )
            .db()?;
            record_version(tx, job_id, &def, &now, false)?;
            JOB_REPO.get(tx, job_id)
        })
    }
}

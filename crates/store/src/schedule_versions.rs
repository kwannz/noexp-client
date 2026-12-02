//! CREAO-16: each scheduled job keeps its latest configurations as numbered versions. A version is
//! the reusable definition only (the same fields as a CREAO-10 task file); the switch, the bound
//! conversation, the next run and the run receipts belong to the live job and never change when an
//! older version is restored.

use chrono::Utc;
use kernel::{AppError, AppResult, ErrorClass, ScheduleJob, ScheduleTrigger};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::model_directory::require_offered;
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

/// How many versions each job keeps; older ones are deleted when a new one is written.
const VERSION_LIMIT: u32 = 20;
/// The history changed after the caller read it (another window saved or restored).
const STALE_HISTORY: &str = "SCH-013";
/// The chosen version is already the job's current configuration.
const ALREADY_CURRENT: &str = "SCH-014";

/// A job's reusable configuration, as one version stores it.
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
    pub(crate) fn of(job: &ScheduleJob) -> Self {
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

/// A job's kept versions, newest (the current configuration) first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleVersionHistory {
    pub limit: u32,
    pub versions: Vec<ScheduleVersion>,
}

fn latest_revision(conn: &Connection, job_id: &str) -> AppResult<Option<u32>> {
    conn.query_row(
        "SELECT MAX(revision) FROM schedule_versions WHERE job_id = ?1",
        params![job_id],
        |row| row.get(0),
    )
    .db()
}

/// Writes `definition` as the job's next version, unless `only_if_changed` and the current version
/// already holds the same definition, then drops versions beyond the limit.
pub(crate) fn record_version(
    conn: &Connection,
    job_id: &str,
    definition: &ScheduleDefinition,
    saved_at: &str,
    only_if_changed: bool,
) -> AppResult<()> {
    let text = serde_json::to_string(definition)?;
    let latest: Option<(u32, String)> = conn
        .query_row(
            "SELECT revision, definition FROM schedule_versions
             WHERE job_id = ?1 ORDER BY revision DESC LIMIT 1",
            params![job_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .db()?;
    if only_if_changed && latest.as_ref().is_some_and(|(_, stored)| *stored == text) {
        return Ok(());
    }
    let revision = latest.map_or(1, |(revision, _)| revision + 1);
    conn.execute(
        "INSERT INTO schedule_versions (job_id, revision, saved_at, definition)
         VALUES (?1, ?2, ?3, ?4)",
        params![job_id, revision, saved_at, text],
    )
    .db()?;
    conn.execute(
        "DELETE FROM schedule_versions WHERE job_id = ?1 AND revision <= ?2",
        params![job_id, i64::from(revision) - i64::from(VERSION_LIMIT)],
    )
    .db()?;
    Ok(())
}

impl SqliteStore {
    pub fn list_schedule_versions(&self, job_id: &str) -> AppResult<ScheduleVersionHistory> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT revision, saved_at, definition FROM schedule_versions
                 WHERE job_id = ?1 ORDER BY revision DESC",
            )
            .db()?;
        let rows = stmt
            .query_map(params![job_id], |row| {
                Ok((
                    row.get::<_, u32>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .db()?;
        let mut versions = Vec::new();
        for row in rows {
            let (revision, saved_at, raw) = row.db()?;
            let definition = serde_json::from_str(&raw).map_err(|err| {
                AppError::Storage(format!(
                    "Version {revision} of scheduled job {job_id} cannot be read: {err}"
                ))
            })?;
            versions.push(ScheduleVersion {
                revision,
                saved_at,
                definition,
            });
        }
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

    /// Makes `revision` the job's configuration again, as a new version. `expected_revision` is the
    /// newest version the caller saw; any other newest version means the job changed meanwhile and
    /// nothing is written. The switch, bound conversation and run receipts are kept. When the job
    /// is on and the trigger changes, its next run is `next_run_at(trigger)`.
    pub fn restore_schedule_version(
        &self,
        job_id: &str,
        revision: u32,
        expected_revision: u32,
        next_run_at: impl FnOnce(&ScheduleTrigger) -> AppResult<Option<String>>,
    ) -> AppResult<ScheduleJob> {
        let mut conn = self.lock_conn()?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .db()?;
        let current = Self::read_schedule_job(&tx, job_id)?;
        if latest_revision(&tx, job_id)? != Some(expected_revision) {
            return Err(AppError::coded(
                STALE_HISTORY,
                ErrorClass::UserFixable,
                format!(
                    "Scheduled job {job_id} changed after its versions were loaded; \
                     reload them and choose again. Nothing was restored."
                ),
            ));
        }
        if revision == expected_revision {
            return Err(AppError::coded(
                ALREADY_CURRENT,
                ErrorClass::UserFixable,
                format!("Version {revision} is already the current configuration."),
            ));
        }
        let raw: String = tx
            .query_row(
                "SELECT definition FROM schedule_versions WHERE job_id = ?1 AND revision = ?2",
                params![job_id, revision],
                |row| row.get(0),
            )
            .optional()
            .db()?
            .ok_or_else(|| {
                AppError::NotFound(format!(
                    "Version {revision} of scheduled job {job_id} is no longer kept"
                ))
            })?;
        let definition: ScheduleDefinition = serde_json::from_str(&raw).map_err(|err| {
            AppError::Storage(format!(
                "Version {revision} of scheduled job {job_id} cannot be read: {err}"
            ))
        })?;
        if let Some(model) = definition.model.as_deref() {
            require_offered(&tx, model)?;
        }
        let next = if !current.enabled {
            None
        } else if current.trigger == definition.trigger {
            current.next_run_at.clone()
        } else {
            next_run_at(&definition.trigger)?
        };
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "UPDATE schedule_jobs SET name = ?2, prompt = ?3, skill_id = ?4, role_id = ?5,
                    model = ?6, timeout_secs = ?7, trigger_json = ?8, tags_json = ?9,
                    next_run_at = ?10, updated_at = ?11
             WHERE id = ?1",
            params![
                job_id,
                definition.name,
                definition.prompt,
                definition.skill_id,
                definition.role_id,
                definition.model,
                definition.timeout_secs.map(i64::from),
                serde_json::to_string(&definition.trigger)?,
                serde_json::to_string(&definition.tags)?,
                next,
                now,
            ],
        )
        .db()?;
        // A restore is always written as a version of its own, so the history shows it happened.
        record_version(&tx, job_id, &definition, &now, false)?;
        let restored = Self::read_schedule_job(&tx, job_id)?;
        tx.commit().db()?;
        Ok(restored)
    }
}

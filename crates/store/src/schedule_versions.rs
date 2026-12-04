//! 职责：管理定时任务可复用定义版本历史（`schedule_versions`，`CREAO-16`）与乐观锁回滚。
//! 边界与依赖：位于 `crates/store`，复用 `crate::repo`、`crate::model_directory::require_offered` 与 `kernel::ScheduleJob`。
//! 核心不变量/约束：每个任务最多保留最近 20 个版本；恢复旧版本仅更新可复用定义并追加新版本号，绝不修改开关、绑定对话或运行历史。

use kernel::{AppError, AppResult, ErrorClass, ScheduleJob, ScheduleTrigger};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::model_directory::require_offered;
use crate::repo::{now_iso, query_one, query_opt, query_vec, RowExt};
use crate::sqlite::SqliteStore;
use crate::DbResultExt;

const VERSION_LIMIT: u32 = 20;
const STALE_HISTORY: &str = "SCH-013";
const ALREADY_CURRENT: &str = "SCH-014";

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleVersionHistory {
    pub limit: u32,
    pub versions: Vec<ScheduleVersion>,
}

fn parse_def(job_id: &str, rev: u32, raw: &str) -> AppResult<ScheduleDefinition> {
    serde_json::from_str(raw).map_err(|err| {
        AppError::Storage(format!(
            "Version {rev} of scheduled job {job_id} cannot be read: {err}"
        ))
    })
}

pub(crate) fn record_version(
    conn: &Connection,
    job_id: &str,
    definition: &ScheduleDefinition,
    saved_at: &str,
    only_if_changed: bool,
) -> AppResult<()> {
    let text = serde_json::to_string(definition)?;
    let latest = query_opt(
        conn,
        "SELECT revision, definition FROM schedule_versions WHERE job_id = ?1 ORDER BY revision DESC LIMIT 1",
        params![job_id],
        |r| Ok((r.col::<u32>(0)?, r.col::<String>(1)?)),
    )?;
    if only_if_changed && latest.as_ref().is_some_and(|(_, stored)| *stored == text) {
        return Ok(());
    }
    let revision = latest.map_or(1, |(rev, _)| rev + 1);
    conn.execute(
        "INSERT INTO schedule_versions (job_id, revision, saved_at, definition) VALUES (?1, ?2, ?3, ?4)",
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
            let current = Self::read_schedule_job(tx, job_id)?;
            let latest: Option<u32> = tx
                .query_row("SELECT MAX(revision) FROM schedule_versions WHERE job_id = ?1", params![job_id], |r| r.get(0))
                .db()?;
            if latest != Some(expected_revision) {
                return Err(AppError::coded(
                    STALE_HISTORY,
                    ErrorClass::UserFixable,
                    format!("Scheduled job {job_id} changed after its versions were loaded; reload them and choose again. Nothing was restored."),
                ));
            }
            if revision == expected_revision {
                return Err(AppError::coded(
                    ALREADY_CURRENT,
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
            Self::read_schedule_job(tx, job_id)
        })
    }
}

use kernel::AppResult;
use rusqlite::Transaction;

use crate::json_column::decode_or;
use crate::schedule_versions::{record_version, ScheduleDefinition};
use crate::schedules::decode_stored_trigger;
use crate::DbResultExt;

/// CREAO-16: numbered configuration versions per scheduled job. Every job that already exists
/// starts its history with its configuration at upgrade, saved at its own `updated_at`.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE schedule_versions (
             job_id TEXT NOT NULL REFERENCES schedule_jobs(id) ON DELETE CASCADE,
             revision INTEGER NOT NULL,
             saved_at TEXT NOT NULL,
             definition TEXT NOT NULL,
             PRIMARY KEY (job_id, revision)
         );",
    )
    .db()?;
    let jobs = {
        let mut stmt = tx
            .prepare(
                "SELECT id, name, prompt, skill_id, role_id, model, timeout_secs, trigger_json,
                        tags_json, updated_at
                 FROM schedule_jobs",
            )
            .db()?;
        let rows = stmt
            .query_map([], |row| {
                let timeout: Option<i64> = row.get(6)?;
                let trigger: String = row.get(7)?;
                let tags: String = row.get(8)?;
                let definition = ScheduleDefinition {
                    name: row.get(1)?,
                    prompt: row.get(2)?,
                    skill_id: row.get(3)?,
                    role_id: row.get(4)?,
                    model: row.get(5)?,
                    timeout_secs: timeout
                        .and_then(|v| u32::try_from(v).ok())
                        .filter(|v| *v > 0),
                    trigger: decode_stored_trigger(&trigger),
                    tags: decode_or(&tags, "schedule_jobs.tags_json", Vec::new),
                };
                Ok((
                    row.get::<_, String>(0)?,
                    definition,
                    row.get::<_, String>(9)?,
                ))
            })
            .db()?;
        rows.collect::<Result<Vec<_>, _>>().db()?
    };
    for (id, definition, updated_at) in jobs {
        record_version(tx, &id, &definition, &updated_at, false)?;
    }
    Ok(())
}

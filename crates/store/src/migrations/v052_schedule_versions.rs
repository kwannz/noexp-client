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

#[cfg(test)]
mod tests {
    use rusqlite::{params, Connection};
    use tempfile::tempdir;

    use crate::migrations::{run_migrations, table_has_column, LATEST_SCHEMA_VERSION, MIGRATIONS};
    use crate::SqliteStore;

    /// CREAO-INT-04: before main's v049 `request_cache_key` was merged in, the CREAO branch
    /// recorded this migration as v049 `schedule_versions`. Such a database is built here as
    /// that branch built it (v001–v043, then this migration recorded as v049) in a real SQLite
    /// file, and must open with the prompt cache key column and its schedule versions kept.
    #[test]
    fn a_creao_database_that_recorded_schedule_versions_as_v049_upgrades() {
        let dir = tempdir().expect("temporary profile");
        let db = dir.path().join("creao-v049.db");
        let mut conn = Connection::open(&db).expect("create database");
        conn.execute_batch("CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);")
            .expect("version table");
        let record =
            |conn: &mut Connection,
             version: u32,
             name: &str,
             apply: fn(&rusqlite::Transaction<'_>) -> kernel::AppResult<()>| {
                let tx = conn.transaction().expect("migration transaction");
                apply(&tx).expect("apply historical migration");
                tx.execute(
                    "INSERT INTO schema_migrations VALUES (?1, ?2, CURRENT_TIMESTAMP)",
                    params![version, name],
                )
                .expect("record version");
                tx.commit().expect("commit version");
            };
        for migration in MIGRATIONS.iter().take_while(|entry| entry.version <= 43) {
            record(
                &mut conn,
                migration.version,
                migration.name,
                migration.apply,
            );
        }
        conn.execute_batch(
            r#"INSERT INTO schedule_jobs(id, name, prompt, model, trigger_json, updated_at)
                VALUES ('job', 'Work', 'Read the project', NULL, '{"kind":"interval","secs":3600}', '2026-12-01T00:00:00Z');"#,
        )
        .expect("scheduled job");
        record(&mut conn, 49, "schedule_versions", super::apply);

        assert_eq!(
            run_migrations(&mut conn).expect("upgrade the CREAO database"),
            LATEST_SCHEMA_VERSION
        );
        assert!(table_has_column(&conn, "request_usage", "prompt_cache_key").expect("columns"));
        let recorded: Vec<(u32, String)> = conn
            .prepare("SELECT version, name FROM schema_migrations WHERE version IN (49, 52) ORDER BY version")
            .expect("query")
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("rows")
            .collect::<Result<_, _>>()
            .expect("versions");
        assert_eq!(
            recorded,
            vec![
                (49, "request_cache_key".to_string()),
                (52, "schedule_versions".to_string())
            ]
        );
        assert_eq!(
            run_migrations(&mut conn).expect("a second open changes nothing"),
            LATEST_SCHEMA_VERSION
        );
        drop(conn);

        let store = SqliteStore::open_with_secret_mode(&db, crate::SecretBackendMode::File)
            .expect("open upgraded store");
        let history = store.list_schedule_versions("job").expect("versions");
        assert_eq!(
            history.versions.len(),
            1,
            "the version saved at the CREAO upgrade is kept"
        );
    }
}

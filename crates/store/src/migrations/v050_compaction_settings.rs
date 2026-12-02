use kernel::AppResult;
use rusqlite::Transaction;

use super::table_has_column;
use crate::DbResultExt;

/// CTX-TRIG-01 (ADR-018 defect #1): the user's automatic compaction settings (on/off, the
/// reserve kept free, the verbatim tail and per-model reserves) as one JSON object on the
/// single settings row. `{}` reads as the defaults: on, `max(16,384, 15% of the window)`,
/// 20,000 tokens kept verbatim, no overrides.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    if table_has_column(tx, "global_config", "compaction_settings_json")? {
        return Ok(());
    }
    tx.execute_batch(
        "ALTER TABLE global_config ADD COLUMN compaction_settings_json TEXT NOT NULL DEFAULT '{}';",
    )
    .db()
}

#[cfg(test)]
mod tests {
    use rusqlite::{params, Connection};
    use tempfile::tempdir;

    use crate::migrations::{run_migrations, LATEST_SCHEMA_VERSION, MIGRATIONS};
    use crate::SqliteStore;

    #[test]
    fn v050_reads_old_settings_as_the_default_compaction_settings_and_saves_new_ones() {
        let dir = tempdir().expect("temporary profile");
        let db = dir.path().join("v045.db");
        let mut conn = Connection::open(&db).expect("create v045 database");
        conn.execute_batch("CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);")
            .expect("version table");
        for migration in MIGRATIONS.iter().take_while(|entry| entry.version <= 45) {
            let tx = conn.transaction().expect("migration transaction");
            (migration.apply)(&tx).expect("apply historical migration");
            tx.execute(
                "INSERT INTO schema_migrations VALUES (?1, ?2, CURRENT_TIMESTAMP)",
                params![migration.version, migration.name],
            )
            .expect("record version");
            tx.commit().expect("commit version");
        }
        assert_eq!(
            run_migrations(&mut conn).expect("upgrade"),
            LATEST_SCHEMA_VERSION
        );
        drop(conn);

        let store = SqliteStore::open_with_secret_mode(&db, crate::SecretBackendMode::File)
            .expect("open upgraded store");
        let config = store.get_config().expect("config");
        assert_eq!(config.compaction, kernel::CompactionSettings::default());

        let changed = kernel::CompactionSettings {
            enabled: false,
            reserve: kernel::CompactionReserve::Percent(30),
            keep_recent_tokens: 8_000,
            model_overrides: vec![kernel::CompactionModelOverride {
                model_id: kernel::DEFAULT_MODEL_ID.into(),
                reserve: kernel::CompactionReserve::Tokens(850_000),
            }],
        };
        let saved = store
            .save_config(&kernel::GlobalConfig {
                compaction: changed.clone(),
                ..config.clone()
            })
            .expect("save compaction settings");
        assert_eq!(saved.compaction, changed);

        let refused = store.save_config(&kernel::GlobalConfig {
            compaction: kernel::CompactionSettings {
                reserve: kernel::CompactionReserve::Percent(99),
                ..changed.clone()
            },
            ..config
        });
        assert!(refused.is_err(), "a 99% reserve is refused");
        assert_eq!(store.get_config().expect("config").compaction, changed);
    }
}

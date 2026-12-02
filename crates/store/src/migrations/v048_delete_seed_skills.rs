use kernel::AppResult;
use rusqlite::Transaction;

use crate::DbResultExt;

/// SEED-SKILLS-DEL-01: the app no longer ships seed skills. Earlier startups wrote them with
/// `is_custom = 0`; saving a skill always sets `is_custom = 1`, so this removes exactly the
/// seeds the user never edited and keeps every skill the user made or changed.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute("DELETE FROM scenario_presets WHERE is_custom = 0", [])
        .db()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use rusqlite::{params, Connection};
    use tempfile::tempdir;

    use crate::migrations::MIGRATIONS;
    use crate::SqliteStore;
    use kernel::Store;

    /// SEED-SKILLS-DEL-01: a v043 database holding the seed skills the app used to ship loses
    /// every unmodified seed on upgrade; a seed the user edited and a skill the user made stay.
    #[test]
    fn upgrade_deletes_the_seeded_skills_and_keeps_the_users_own() {
        let dir = tempdir().expect("temporary profile");
        let db = dir.path().join("seeded.db");
        let mut conn = Connection::open(&db).expect("create v043 database");
        conn.execute_batch("CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);")
            .expect("version table");
        for migration in MIGRATIONS.iter().take_while(|entry| entry.version <= 43) {
            let tx = conn.transaction().expect("migration transaction");
            (migration.apply)(&tx).expect("apply historical migration");
            tx.execute(
                "INSERT INTO schema_migrations VALUES (?1, ?2, CURRENT_TIMESTAMP)",
                params![migration.version, migration.name],
            )
            .expect("record version");
            tx.commit().expect("commit version");
        }
        // Rows as the old startup seeding wrote them (`builtin_version` 3, `is_custom` 0), one seed
        // the user later edited (saving a skill sets `is_custom` 1), and one skill the user made.
        conn.execute_batch(
            "INSERT INTO scenario_presets
                 (id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model,
                  sort_order, builtin_version, is_custom)
             VALUES
                 ('code-review', 'Code Review', 's', 'code', 'p', '[]', 'm', 0, 3, 0),
                 ('browser-research', 'Browser Research', 's', 'globe', 'p', '[]', 'm', 3, 3, 0),
                 ('daily-briefing', 'Executive Daily Briefing', 's', 'sparkles', 'p', '[]', 'm', 7, 3, 0),
                 ('academic-translation', 'My Translator', 's', 'languages', 'mine', '[]', 'm', 1, 3, 1),
                 ('skill-mine', 'Release Notes', 's', 'sparkles', 'Write release notes', '[]', 'm', 100, 0, 1);",
        )
        .expect("seeded and user skills");
        drop(conn);

        let store = SqliteStore::open_with_secret_mode(&db, crate::SecretBackendMode::File)
            .expect("upgrade store");
        let mut ids: Vec<String> = store
            .list_skills()
            .expect("list skills")
            .into_iter()
            .map(|skill| skill.id)
            .collect();
        ids.sort();
        assert_eq!(ids, ["academic-translation", "skill-mine"]);
        let mine = store.get_skill("skill-mine").expect("read").expect("kept");
        assert_eq!(mine.system_prompt, "Write release notes");
        let edited = store
            .get_skill("academic-translation")
            .expect("read")
            .expect("kept");
        assert_eq!(edited.system_prompt, "mine");
        drop(store);

        // Opening again seeds nothing back.
        let reopened = SqliteStore::open_with_secret_mode(&db, crate::SecretBackendMode::File)
            .expect("reopen store");
        assert_eq!(reopened.list_skills().expect("list again").len(), 2);
    }
}

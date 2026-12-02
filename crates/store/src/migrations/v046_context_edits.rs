use kernel::AppResult;
use rusqlite::Transaction;

use crate::DbResultExt;

/// CTX-OVF-01 (ADR-018 F): pi's `context_edit` in its smallest form. A row moves a message out
/// of (or back into) what the model is sent, without touching the message: the history keeps
/// it. The latest row for a message wins. Rows are written when a run ends on a context
/// overflow it could not recover from (`context_overflow`, which omits that run's reply) and
/// when the user unmutes a message such a row omitted (`user`, which restores it). The user's
/// own mute stays the `message_nodes.muted_from_context` column.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS context_edits (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            conversation_id TEXT NOT NULL,
            target_message_id TEXT NOT NULL REFERENCES message_nodes(id) ON DELETE CASCADE,
            omitted INTEGER NOT NULL CHECK (omitted IN (0, 1)),
            reason TEXT NOT NULL CHECK (reason IN ('context_overflow', 'user')),
            run_id TEXT,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_context_edits_target ON context_edits(target_message_id, id);",
    )
    .db()
}

#[cfg(test)]
mod tests {
    use rusqlite::{params, Connection};
    use tempfile::tempdir;

    use crate::migrations::{run_migrations, LATEST_SCHEMA_VERSION, MIGRATIONS};
    use crate::SqliteStore;

    /// A database at v048 that never ran v046 (it was reserved while v048 landed) gains the
    /// table, keeps its messages and mutes, and context edits then decide what is omitted.
    #[test]
    fn v046_adds_context_edits_to_a_v048_database_and_the_latest_edit_wins() {
        let dir = tempdir().expect("temporary profile");
        let db = dir.path().join("v048.db");
        let mut conn = Connection::open(&db).expect("create v048 database");
        conn.execute_batch("CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);")
            .expect("version table");
        for migration in MIGRATIONS.iter().filter(|entry| entry.version != 46) {
            let tx = conn.transaction().expect("migration transaction");
            (migration.apply)(&tx).expect("apply historical migration");
            tx.execute(
                "INSERT INTO schema_migrations VALUES (?1, ?2, CURRENT_TIMESTAMP)",
                params![migration.version, migration.name],
            )
            .expect("record version");
            tx.commit().expect("commit version");
        }
        drop(conn);
        // A store opened before v046 would have run it; write the old rows with SQL instead.
        let mut conn = Connection::open(&db).expect("reopen v048 database");
        conn.execute_batch(
            "INSERT INTO conversations (id, title, active_model, created_at, updated_at, root_message_id)
                 VALUES ('chat', 'Old', 'gpt-6.1-terra', '2026-01-01T00:00:00Z',
                         '2026-01-01T00:00:00Z', 'u1');
             INSERT INTO message_nodes (id, conversation_id, parent_id, children_ids_json,
                 active_child_id, role, content, muted_from_context, token_count,
                 attachments_json, created_at)
                 VALUES ('u1', 'chat', NULL, '[\"a1\"]', 'a1', 'user', 'Question', 0, 3, '[]',
                         '2026-01-01T00:00:01Z'),
                        ('a1', 'chat', 'u1', '[]', NULL, 'assistant', 'Answer', 1, 3, '[]',
                         '2026-01-01T00:00:02Z');",
        )
        .expect("old conversation");
        assert_eq!(
            run_migrations(&mut conn).expect("upgrade"),
            LATEST_SCHEMA_VERSION
        );
        let edits: i64 = conn
            .query_row("SELECT COUNT(*) FROM context_edits", [], |row| row.get(0))
            .expect("context_edits exists");
        assert_eq!(edits, 0);
        drop(conn);

        let store = SqliteStore::open_with_secret_mode(&db, crate::SecretBackendMode::File)
            .expect("open upgraded store");
        let path = store.get_active_path_nodes("chat").expect("path");
        assert_eq!(path.len(), 2);
        assert!(!path[0].muted_from_context);
        assert!(path[1].muted_from_context, "the user's mute is kept");
        assert_eq!(path[1].content, "Answer");

        let epoch = store.context_epoch("chat").expect("epoch");
        store
            .omit_from_context("chat", "u1", "run-overflow")
            .expect("omit");
        assert!(store.get_message_node("u1").expect("u1").muted_from_context);
        assert_eq!(
            store.get_message_node("u1").expect("u1").content,
            "Question"
        );
        assert_eq!(store.context_epoch("chat").expect("epoch"), epoch + 1);
        assert!(store
            .omit_from_context("other", "u1", "run-overflow")
            .is_err());

        let restored = store
            .set_message_muted("chat", "u1", false)
            .expect("unmute");
        assert!(
            !restored.muted_from_context,
            "the user's restore is the latest edit"
        );
        let reasons: Vec<(i64, String)> = {
            let conn = Connection::open(&db).expect("inspect");
            let mut stmt = conn
                .prepare("SELECT omitted, reason FROM context_edits ORDER BY id")
                .expect("edits");
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .expect("rows")
                .collect::<Result<_, _>>()
                .expect("read edits")
        };
        assert_eq!(
            reasons,
            vec![(1, "context_overflow".to_string()), (0, "user".to_string())]
        );
        let muted = store.set_message_muted("chat", "u1", true).expect("mute");
        assert!(muted.muted_from_context);
    }
}

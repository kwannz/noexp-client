use kernel::AppResult;
use rusqlite::Transaction;

use crate::DbResultExt;

/// CTX-ITEMS-01 (ADR-018 defect #2): a run's function calls and tool outputs, kept with the
/// reply they belong to so later requests send them again (pi stores tool-call and tool-result
/// entries; opencode replays tool parts). A row goes with its reply when the reply is deleted.
/// `tokens` is the item's estimate, which the reply's `token_count` includes.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS run_items (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            message_id TEXT NOT NULL REFERENCES message_nodes(id) ON DELETE CASCADE,
            run_id TEXT NOT NULL,
            turn INTEGER NOT NULL,
            kind TEXT NOT NULL CHECK (kind IN ('function_call', 'function_call_output')),
            call_id TEXT NOT NULL,
            name TEXT,
            body TEXT NOT NULL,
            tokens INTEGER NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_run_items_message ON run_items(message_id, id);",
    )
    .db()
}

#[cfg(test)]
mod tests {
    use rusqlite::{params, Connection};
    use tempfile::tempdir;

    use crate::migrations::{run_migrations, LATEST_SCHEMA_VERSION, MIGRATIONS};
    use crate::SqliteStore;
    use kernel::RunItem;

    #[test]
    fn v047_adds_run_items_to_a_v049_profile_and_they_go_with_their_reply() {
        let dir = tempdir().expect("temporary profile");
        let db = dir.path().join("v049.db");
        let mut conn = Connection::open(&db).expect("create v049 database");
        conn.execute_batch("CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);")
            .expect("version table");
        for migration in MIGRATIONS.iter().filter(|entry| entry.version != 47) {
            let tx = conn.transaction().expect("migration transaction");
            (migration.apply)(&tx).expect("apply historical migration");
            tx.execute(
                "INSERT INTO schema_migrations VALUES (?1, ?2, CURRENT_TIMESTAMP)",
                params![migration.version, migration.name],
            )
            .expect("record version");
            tx.commit().expect("commit version");
        }
        conn.execute_batch(
            "INSERT INTO conversations (id, title, active_model, root_message_id, created_at, updated_at)
                 VALUES ('chat', 'Old', 'gpt-6.1-terra', 'reply', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');
             INSERT INTO message_nodes (id, conversation_id, role, content, token_count, created_at)
                 VALUES ('reply', 'chat', 'assistant', 'Old reply', 3, '2026-12-01T00:00:00Z');",
        )
        .expect("v049 reply");
        assert_eq!(
            run_migrations(&mut conn).expect("upgrade"),
            LATEST_SCHEMA_VERSION
        );
        drop(conn);

        let store = SqliteStore::open_with_secret_mode(&db, crate::SecretBackendMode::File)
            .expect("open upgraded store");
        assert!(store.run_items(&["reply"]).expect("none yet").is_empty());
        let call = RunItem::FunctionCall {
            call_id: "call_a".into(),
            name: "read_file".into(),
            arguments: r#"{"path":"README.md"}"#.into(),
        };
        let output = RunItem::FunctionCallOutput {
            call_id: "call_a".into(),
            output: "x".repeat(400),
        };
        store
            .append_run_item("reply", "run", 1, &call)
            .expect("store call");
        store
            .append_run_item("reply", "run", 1, &output)
            .expect("store output");
        let items = store.run_items(&["reply", "absent"]).expect("items");
        let stored: Vec<_> = items["reply"].iter().map(|r| r.item.clone()).collect();
        assert_eq!(stored, vec![call.clone(), output.clone()]);
        let reply = store.get_message_node("reply").expect("reply");
        assert_eq!(
            reply.token_count,
            3 + call.estimated_tokens() + output.estimated_tokens(),
            "the reply's count includes its items"
        );
        // A later content update keeps the items in the count.
        let updated = store
            .update_message_content_and_usage("reply", "New reply", None, None)
            .expect("update");
        let mut text_only = updated.clone();
        text_only.token_count = 0;
        assert_eq!(
            updated.token_count,
            kernel::estimate_message_tokens(&text_only)
                + call.estimated_tokens()
                + output.estimated_tokens()
        );

        store.delete_message_node("reply").expect("delete reply");
        assert!(store.run_items(&["reply"]).expect("gone").is_empty());
    }
}

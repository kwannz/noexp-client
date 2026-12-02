use kernel::AppResult;
use rusqlite::Transaction;

use super::table_has_column;
use crate::DbResultExt;

/// CTX-ACCT-01 (ADR-018 defect #5): the context count anchors on what the gateway reported, as
/// pi does, instead of an estimate scaled by a per-model calibration factor.
///
/// - `request_usage` keeps one row per model request that sent a conversation's context: the
///   reply message it wrote, the gateway's input, cached, output, reasoning and total tokens
///   (NULL when not reported), and the conversation's context epoch at that time.
/// - `conversations.context_epoch` rises on every compaction, restore and mute, so usage
///   recorded before such an edit no longer counts (pi drops usage older than a compaction or
///   context edit).
/// - `model_calibration` is dropped: its factor compared the summed prompt tokens of a whole
///   run with the estimate of its first request, so tool-heavy runs pushed it to the 4.0 cap.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS request_usage (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            conversation_id TEXT NOT NULL,
            run_id TEXT NOT NULL,
            message_id TEXT NOT NULL REFERENCES message_nodes(id) ON DELETE CASCADE,
            input_tokens INTEGER,
            cached_tokens INTEGER,
            output_tokens INTEGER,
            reasoning_tokens INTEGER,
            total_tokens INTEGER,
            context_epoch INTEGER NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_request_usage_message ON request_usage(message_id, id);
        CREATE INDEX IF NOT EXISTS idx_request_usage_conversation ON request_usage(conversation_id);",
    )
    .db()?;
    if !table_has_column(tx, "conversations", "context_epoch")? {
        tx.execute_batch(
            "ALTER TABLE conversations ADD COLUMN context_epoch INTEGER NOT NULL DEFAULT 0;",
        )
        .db()?;
    }
    let calibrated_models: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'model_calibration'",
            [],
            |row| row.get(0),
        )
        .db()?;
    if calibrated_models > 0 {
        let rows: i64 = tx
            .query_row("SELECT COUNT(*) FROM model_calibration", [], |row| {
                row.get(0)
            })
            .db()?;
        tx.execute_batch("DROP TABLE model_calibration;").db()?;
        if rows > 0 {
            tracing::info!(
                target: "noexp::migrations",
                dropped_calibrations = rows,
                "v045 dropped the model calibration table; context counts now anchor on gateway usage"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use rusqlite::{params, Connection};
    use tempfile::tempdir;

    use super::table_has_column;
    use crate::migrations::{run_migrations, LATEST_SCHEMA_VERSION, MIGRATIONS};
    use crate::SqliteStore;

    #[test]
    fn v045_drops_calibration_and_scopes_request_usage_to_the_context_epoch() {
        let dir = tempdir().expect("temporary profile");
        let db = dir.path().join("v044.db");
        let mut conn = Connection::open(&db).expect("create v044 database");
        conn.execute_batch("CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);")
            .expect("version table");
        for migration in MIGRATIONS.iter().take_while(|entry| entry.version <= 44) {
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
            "INSERT INTO model_calibration VALUES ('gpt-6', 4.0, 12, '2026-01-01');
             INSERT INTO conversations(id, title, active_model, created_at, updated_at)
                 VALUES ('chat', 'Kept chat', 'gpt-6', '2026-01-01', '2026-01-02');
             INSERT INTO message_nodes(id, conversation_id, role, content, created_at)
                 VALUES ('a1', 'chat', 'assistant', 'answer', '2026-01-01');",
        )
        .expect("v044 rows");
        assert_eq!(
            run_migrations(&mut conn).expect("upgrade"),
            LATEST_SCHEMA_VERSION
        );
        assert!(
            conn.prepare("SELECT 1 FROM model_calibration").is_err(),
            "calibration table dropped"
        );
        assert!(table_has_column(&conn, "conversations", "context_epoch").unwrap());
        drop(conn);

        let store = SqliteStore::open_with_secret_mode(&db, crate::SecretBackendMode::File)
            .expect("open upgraded store");
        let usage = kernel::GatewayReportedUsage {
            prompt_tokens: Some(900),
            completion_tokens: Some(40),
            total_tokens: Some(940),
            cached_tokens: Some(512),
            reasoning_tokens: Some(16),
        };
        store
            .record_request_usage(
                "chat",
                "run-1",
                "a1",
                store.context_epoch("chat").expect("epoch"),
                &usage,
                kernel::PromptCacheKey::Sent,
            )
            .expect("record");
        let reported = store.reported_context("chat").expect("reported");
        assert_eq!(
            reported,
            vec![kernel::ReportedContext {
                message_id: "a1".into(),
                tokens: 940
            }]
        );
        store.set_message_muted("chat", "a1", true).expect("mute");
        store
            .set_message_muted("chat", "a1", false)
            .expect("unmute");
        assert!(
            store
                .reported_context("chat")
                .expect("after edit")
                .is_empty(),
            "usage before a context edit is stale"
        );
        assert_eq!(store.get_conversation("chat").unwrap().title, "Kept chat");
    }
}

use kernel::AppResult;
use rusqlite::Transaction;

use super::table_has_column;
use crate::DbResultExt;

/// CTX-CACHE-01 (ADR-018 defect #6): whether each recorded request carried `prompt_cache_key`,
/// so the budget drawer can say when the gateway refused it. Requests recorded before this
/// column existed never sent the key, so they read as `not_sent`.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    if table_has_column(tx, "request_usage", "prompt_cache_key")? {
        return Ok(());
    }
    tx.execute_batch(
        "ALTER TABLE request_usage ADD COLUMN prompt_cache_key TEXT NOT NULL DEFAULT 'not_sent'
            CHECK (prompt_cache_key IN ('not_sent', 'sent', 'rejected'));",
    )
    .db()
}

#[cfg(test)]
mod tests {
    use rusqlite::{params, Connection};
    use tempfile::tempdir;

    use crate::migrations::{run_migrations, LATEST_SCHEMA_VERSION, MIGRATIONS};
    use crate::SqliteStore;
    use kernel::{GatewayReportedUsage, LastRequestCache, PromptCacheKey};

    #[test]
    fn v049_reads_old_request_usage_as_not_sent_and_records_a_refused_key() {
        let dir = tempdir().expect("temporary profile");
        let db = dir.path().join("v048.db");
        let mut conn = Connection::open(&db).expect("create v048 database");
        conn.execute_batch("CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TEXT NOT NULL);")
            .expect("version table");
        for migration in MIGRATIONS.iter().take_while(|entry| entry.version <= 48) {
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
             INSERT INTO message_nodes (id, conversation_id, role, content, created_at)
                 VALUES ('reply', 'chat', 'assistant', 'Old reply', '2026-12-01T00:00:00Z');
             INSERT INTO request_usage (conversation_id, run_id, message_id, input_tokens,
                 cached_tokens, output_tokens, reasoning_tokens, total_tokens, context_epoch,
                 created_at)
                 VALUES ('chat', 'run', 'reply', 900, 512, 40, NULL, 940, 0,
                     '2026-12-01T00:00:00Z');",
        )
        .expect("v048 request usage row");
        assert_eq!(
            run_migrations(&mut conn).expect("upgrade"),
            LATEST_SCHEMA_VERSION
        );
        drop(conn);

        let store = SqliteStore::open_with_secret_mode(&db, crate::SecretBackendMode::File)
            .expect("open upgraded store");
        assert_eq!(
            store.last_request_cache("chat").expect("last request"),
            Some(LastRequestCache {
                input_tokens: Some(900),
                cached_tokens: Some(512),
                cache_key: PromptCacheKey::NotSent,
            })
        );

        let usage = GatewayReportedUsage {
            prompt_tokens: Some(1_000),
            cached_tokens: None,
            ..GatewayReportedUsage::default()
        };
        store
            .record_request_usage("chat", "run2", "reply", 0, &usage, PromptCacheKey::Rejected)
            .expect("record a request whose key was refused");
        assert_eq!(
            store.last_request_cache("chat").expect("last request"),
            Some(LastRequestCache {
                input_tokens: Some(1_000),
                cached_tokens: None,
                cache_key: PromptCacheKey::Rejected,
            })
        );
        assert_eq!(store.last_request_cache("empty").expect("none"), None);
    }
}

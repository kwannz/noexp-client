use rusqlite::Transaction;

use crate::migrations::table_has_column;
use crate::DbResultExt;
use kernel::AppResult;

/// Stage 4 schema migration:
/// 1. `message_nodes.token_count`: precomputed token count stored on write for O(N) budget compilation.
/// 2. `compaction_segments`: tracks Levels 1-3 compaction segments with saved tokens & restore toggle.
/// 3. `model_calibration`: per-model token estimator calibration factor from real `prompt_tokens`.
/// 4. `ssh_hosts`: OpenSSH alias-only configuration (no stored connection status, S-06).
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    if !table_has_column(tx, "message_nodes", "token_count")? {
        tx.execute(
            "ALTER TABLE message_nodes ADD COLUMN token_count INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .db()?;
    }

    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS compaction_segments (
            id TEXT PRIMARY KEY,
            conversation_id TEXT NOT NULL,
            level TEXT NOT NULL,
            start_message_id TEXT NOT NULL,
            end_message_id TEXT NOT NULL,
            message_count INTEGER NOT NULL DEFAULT 0,
            original_tokens INTEGER NOT NULL DEFAULT 0,
            compacted_tokens INTEGER NOT NULL DEFAULT 0,
            saved_tokens INTEGER NOT NULL DEFAULT 0,
            summary_text TEXT NOT NULL,
            restored INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_compaction_segments_conv
            ON compaction_segments(conversation_id, created_at);

        CREATE TABLE IF NOT EXISTS model_calibration (
            model_id TEXT PRIMARY KEY,
            factor REAL NOT NULL DEFAULT 1.0,
            sample_count INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS ssh_hosts (
            id TEXT PRIMARY KEY,
            alias TEXT NOT NULL,
            label TEXT NOT NULL,
            read_only_mode INTEGER NOT NULL DEFAULT 1,
            updated_at TEXT NOT NULL
        );
        ",
    )
    .db()?;

    // Idempotently migrate legacy ssh_profiles rows (if any) into alias-only ssh_hosts.
    let has_legacy_ssh: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'ssh_profiles'",
            [],
            |row| row.get(0),
        )
        .db()?;
    if has_legacy_ssh > 0 {
        tx.execute(
            "INSERT OR IGNORE INTO ssh_hosts (id, alias, label, read_only_mode, updated_at)
             SELECT id, host, label, read_only_mode, updated_at FROM ssh_profiles
             WHERE TRIM(host) != '' AND SUBSTR(TRIM(host), 1, 1) != '-'",
            [],
        )
        .db()?;
    }

    Ok(())
}

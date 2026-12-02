use kernel::AppResult;
use rusqlite::Transaction;

use crate::DbResultExt;

/// GW-MODELS: the chat models of the last successful NOEXP directory sync. Saved settings,
/// conversations and schedules may name only these models.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE model_directory (
            model_id TEXT PRIMARY KEY NOT NULL,
            synced_at TEXT NOT NULL
        );",
    )
    .db()
}

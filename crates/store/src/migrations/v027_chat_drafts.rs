use kernel::AppResult;
use rusqlite::Transaction;

use crate::DbResultExt;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE conversation_drafts (
            conversation_id TEXT PRIMARY KEY NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
            text TEXT NOT NULL,
            revision INTEGER NOT NULL CHECK (revision BETWEEN 1 AND 4294967295)
        );",
    ).db()
}

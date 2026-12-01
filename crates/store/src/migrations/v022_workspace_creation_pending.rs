use kernel::AppResult;
use rusqlite::Transaction;

use crate::DbResultExt;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "ALTER TABLE conversations ADD COLUMN workspace_creation_pending INTEGER
         NOT NULL DEFAULT 0 CHECK (workspace_creation_pending IN (0, 1))",
    )
    .db()
}

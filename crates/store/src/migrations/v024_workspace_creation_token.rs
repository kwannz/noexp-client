use kernel::AppResult;
use rusqlite::Transaction;
use crate::DbResultExt;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "ALTER TABLE conversations ADD COLUMN workspace_creation_token BLOB
         CHECK (workspace_creation_token IS NULL OR
             (typeof(workspace_creation_token) = 'blob' AND length(workspace_creation_token) = 16));",
    ).db()
}

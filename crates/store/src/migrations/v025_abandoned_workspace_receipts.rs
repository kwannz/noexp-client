use crate::DbResultExt;
use kernel::AppResult;
use rusqlite::Transaction;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE abandoned_workspace_receipts (
             token BLOB PRIMARY KEY NOT NULL CHECK (typeof(token) = 'blob' AND length(token) = 16),
             path TEXT NOT NULL
         ) WITHOUT ROWID;",
    )
    .db()
}

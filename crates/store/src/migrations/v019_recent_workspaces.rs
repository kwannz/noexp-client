use kernel::AppResult;
use rusqlite::Transaction;

use crate::DbResultExt;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE recent_workspaces (
             visit_id INTEGER PRIMARY KEY,
             path TEXT NOT NULL UNIQUE
         );
         INSERT INTO recent_workspaces (path)
         SELECT workspace_root FROM conversations
         WHERE workspace_root IS NOT NULL AND TRIM(workspace_root) != ''
         GROUP BY workspace_root ORDER BY MAX(updated_at), workspace_root;",
    )
    .db()
}

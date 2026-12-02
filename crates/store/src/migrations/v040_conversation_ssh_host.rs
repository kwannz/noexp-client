use crate::DbResultExt;
use kernel::AppResult;
use rusqlite::Transaction;

/// SSH-01-UI: the SSH server each conversation works on (NULL = local). Deleting the server
/// makes its conversations local again.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch("ALTER TABLE conversations ADD COLUMN ssh_profile_id TEXT REFERENCES ssh_hosts(id) ON DELETE SET NULL;").db()
}

use crate::DbResultExt;
use kernel::AppResult;
use rusqlite::Transaction;

/// SSH-01: the remote working directory chosen for each SSH host (NULL = the login directory).
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch("ALTER TABLE ssh_hosts ADD COLUMN remote_dir TEXT;")
        .db()
}

use rusqlite::Transaction;

use crate::DbResultExt;
use kernel::AppResult;

/// Schema v12: adds per-job configurable `timeout_secs` to `schedule_jobs`.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch("ALTER TABLE schedule_jobs ADD COLUMN timeout_secs INTEGER;")
        .db()?;
    Ok(())
}

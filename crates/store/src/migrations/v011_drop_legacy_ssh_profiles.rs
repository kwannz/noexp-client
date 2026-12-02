//! Migration v011: drops the legacy `ssh_profiles` table superseded by `ssh_hosts` in v005 (M12 #5).

use rusqlite::Transaction;

use crate::DbResultExt;
use kernel::AppResult;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch("DROP TABLE IF EXISTS ssh_profiles;")
        .db()?;
    Ok(())
}

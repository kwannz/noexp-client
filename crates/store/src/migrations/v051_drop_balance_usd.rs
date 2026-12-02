//! Migration v051 (ACCT-BAL-01): drops `global_config.balance_usd`. No product code ever wrote a
//! gateway balance into it, so it only carried 0 (or a stale value) to the client. Numbered v044
//! on the account branch; renumbered v051 when it merged after P1's v044-v050 (NC-CL-10).

use kernel::AppResult;
use rusqlite::Transaction;

use super::table_has_column;
use crate::DbResultExt;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    if table_has_column(tx, "global_config", "balance_usd")? {
        tx.execute_batch("ALTER TABLE global_config DROP COLUMN balance_usd;")
            .db()?;
    }
    Ok(())
}

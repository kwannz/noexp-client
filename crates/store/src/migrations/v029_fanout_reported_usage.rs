use crate::DbResultExt;
use kernel::AppResult;
use rusqlite::Transaction;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    // Preserve the original counters as historical data. They used zero for both
    // missing and reported usage, so cannot establish complete gateway totals.
    // Only the reported JSON is read and written by the current product.
    tx.execute_batch("ALTER TABLE fanout_branches ADD COLUMN reported_usage_json TEXT;")
        .db()
}

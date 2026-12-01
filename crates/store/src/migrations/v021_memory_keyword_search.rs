use crate::DbResultExt;
use kernel::AppResult;
use rusqlite::Transaction;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "UPDATE global_config SET gateway_migration_notice = 1
             WHERE EXISTS (SELECT 1 FROM palaces WHERE keyword_only = 0);
         UPDATE palaces SET keyword_only = 1 WHERE keyword_only = 0;",
    )
    .db()
}

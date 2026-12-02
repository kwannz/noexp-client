use crate::DbResultExt;
use kernel::{AppResult, DEFAULT_MODEL_ID};
use rusqlite::Transaction;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    let corrected = tx
        .execute(
            "UPDATE schedule_jobs SET model = ?1 WHERE model <> ?1",
            [DEFAULT_MODEL_ID],
        )
        .db()?;
    if corrected > 0 {
        tx.execute("UPDATE global_config SET gateway_migration_notice = 1", [])
            .db()?;
    }
    Ok(())
}

use rusqlite::Transaction;

use super::table_has_column;
use crate::DbResultExt;
use kernel::AppResult;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    if !table_has_column(tx, "offloaded_refs", "conversation_id")? {
        tx.execute(
            "ALTER TABLE offloaded_refs ADD COLUMN conversation_id TEXT REFERENCES conversations(id) ON DELETE CASCADE",
            [],
        )
        .db()?;
    }
    tx.execute(
        "CREATE INDEX IF NOT EXISTS idx_offloaded_refs_conversation_id
            ON offloaded_refs(conversation_id)",
        [],
    )
    .db()?;
    Ok(())
}

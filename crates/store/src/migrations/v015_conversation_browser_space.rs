//! Schema migration v015: M14 persistent browsing space ID per conversation.

use rusqlite::Transaction;

use crate::migrations::table_has_column;
use crate::DbResultExt;
use kernel::AppResult;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    if !table_has_column(tx, "conversations", "browser_space_id")? {
        tx.execute(
            "ALTER TABLE conversations ADD COLUMN browser_space_id TEXT",
            [],
        )
        .db()?;
    }
    Ok(())
}

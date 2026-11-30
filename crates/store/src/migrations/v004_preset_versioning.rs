use rusqlite::Transaction;

use super::table_has_column;
use crate::DbResultExt;
use kernel::AppResult;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    if !table_has_column(tx, "scenario_presets", "builtin_version")? {
        tx.execute(
            "ALTER TABLE scenario_presets ADD COLUMN builtin_version INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .db()?;
    }
    if !table_has_column(tx, "scenario_presets", "is_custom")? {
        tx.execute(
            "ALTER TABLE scenario_presets ADD COLUMN is_custom INTEGER NOT NULL DEFAULT 0",
            [],
        )
        .db()?;
    }
    Ok(())
}

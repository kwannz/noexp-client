use kernel::AppResult;
use rusqlite::Transaction;

use crate::DbResultExt;

/// SEED-SKILLS-DEL-01: the app no longer ships seed skills. Earlier startups wrote them with
/// `is_custom = 0`; saving a skill always sets `is_custom = 1`, so this removes exactly the
/// seeds the user never edited and keeps every skill the user made or changed.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute("DELETE FROM scenario_presets WHERE is_custom = 0", [])
        .db()
        .map(|_| ())
}

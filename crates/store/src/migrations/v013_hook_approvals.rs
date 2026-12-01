use rusqlite::Transaction;

use crate::DbResultExt;
use kernel::AppResult;

/// Schema v13 (Card 3.5 Item 4 / R16): persists user-approved SHA-256 digests for
/// untrusted repository `<workspace_root>/.noexp/hooks.json` configurations.
/// Note: v11/v12 were assigned in Card 2.5 (`drop_legacy_ssh_profiles`, `schedule_timeout`);
/// v14 is reserved for Card 3.5 Item 3 (`R14`).
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS hook_approvals (
            workspace_root TEXT PRIMARY KEY,
            config_sha256 TEXT NOT NULL,
            approved_at TEXT NOT NULL
        );",
    )
    .db()?;
    Ok(())
}

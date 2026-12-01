//! Schema migration v018 (Card 6.1 / 6.2):
//! - Normalizes legacy 4-tier `permission_mode` values (`supervised`/`auto_edit` -> `collaborate`,
//!   `auto` -> `yolo`) in `conversations` and `global_config`.
//! - Persists conversation-scoped file-edit grants (`conversation_file_edit_grants`) for M5 Collaborate mode.
//! - Persists workspace-level `.noexp/skills` SHA-256 approvals (`workspace_skill_approvals`) for R9.

use rusqlite::Transaction;

use crate::DbResultExt;
use kernel::AppResult;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "UPDATE conversations
         SET permission_mode = 'collaborate'
         WHERE LOWER(TRIM(permission_mode)) IN ('supervised', 'auto_edit', 'autoedit');
         UPDATE conversations
         SET permission_mode = 'yolo'
         WHERE LOWER(TRIM(permission_mode)) = 'auto';
         UPDATE global_config
         SET default_permission_mode = 'collaborate'
         WHERE LOWER(TRIM(default_permission_mode)) IN ('supervised', 'auto_edit', 'autoedit');
         UPDATE global_config
         SET default_permission_mode = 'yolo'
         WHERE LOWER(TRIM(default_permission_mode)) = 'auto';
         CREATE TABLE IF NOT EXISTS conversation_file_edit_grants (
             conversation_id TEXT PRIMARY KEY,
             granted_at TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS workspace_skill_approvals (
             workspace_root TEXT NOT NULL,
             skill_name TEXT NOT NULL,
             skill_sha256 TEXT NOT NULL,
             approved_at TEXT NOT NULL,
             PRIMARY KEY (workspace_root, skill_name)
         );",
    )
    .db()?;
    Ok(())
}

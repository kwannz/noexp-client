//! Schema migration v014: R14 plan verification/open_questions and model routing/reasoning effort.
//!
//! NOTE: Version 13 (`v013_*`) is intentionally reserved for `hook_approvals` on the parallel
//! `r13-r16` branch so merging `r13-r16` and `r14` has ZERO migration version collision.

use rusqlite::Transaction;

use crate::migrations::table_has_column;
use crate::DbResultExt;
use kernel::AppResult;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    if !table_has_column(tx, "workflow_states", "verification_json")? {
        tx.execute(
            "ALTER TABLE workflow_states ADD COLUMN verification_json TEXT NOT NULL DEFAULT '[]'",
            [],
        )
        .db()?;
    }
    if !table_has_column(tx, "workflow_states", "open_questions_json")? {
        tx.execute(
            "ALTER TABLE workflow_states ADD COLUMN open_questions_json TEXT NOT NULL DEFAULT '[]'",
            [],
        )
        .db()?;
    }
    Ok(())
}

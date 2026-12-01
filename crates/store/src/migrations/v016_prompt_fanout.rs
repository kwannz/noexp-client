//! Schema migration v016: R15 Prompt Fanout sessions and parallel model branches.

use rusqlite::Transaction;

use crate::DbResultExt;
use kernel::AppResult;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS fanout_sessions (
            session_id TEXT PRIMARY KEY,
            conversation_id TEXT NOT NULL,
            workspace_root TEXT NOT NULL,
            prompt TEXT NOT NULL,
            base_checkpoint_id TEXT NOT NULL,
            base_sha TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'running',
            merged_branch_id TEXT,
            pre_merge_checkpoint_id TEXT,
            merge_outcome_json TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_fanout_sessions_conv
            ON fanout_sessions (conversation_id, updated_at DESC);
        CREATE INDEX IF NOT EXISTS idx_fanout_sessions_status
            ON fanout_sessions (status);
        CREATE TABLE IF NOT EXISTS fanout_branches (
            branch_id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL,
            position INTEGER NOT NULL DEFAULT 0,
            model_id TEXT NOT NULL,
            branch_name TEXT NOT NULL,
            worktree_path TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'pending',
            reply TEXT NOT NULL DEFAULT '',
            error TEXT,
            verification_status TEXT NOT NULL DEFAULT 'pending',
            diff TEXT NOT NULL DEFAULT '',
            changed_files_json TEXT NOT NULL DEFAULT '[]',
            prompt_tokens INTEGER NOT NULL DEFAULT 0,
            completion_tokens INTEGER NOT NULL DEFAULT 0,
            duration_ms INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL,
            FOREIGN KEY (session_id) REFERENCES fanout_sessions(session_id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_fanout_branches_session
            ON fanout_branches (session_id, position ASC);",
    )
    .db()?;
    Ok(())
}

use rusqlite::Transaction;

use crate::DbResultExt;
use kernel::AppResult;

/// Migration v009 (Round 3 v0.4.0):
/// - Extends `global_config` with permission mode, command allow/deny prefix lists, and strict_grounding
/// - Extends `conversations` with per-conversation `permission_mode`, `workspace_root`, `worktree_path`, `worktree_branch`
/// - Creates `git_checkpoints`, `workflow_states`, and `terminal_history` tables.
pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS git_checkpoints (
            id TEXT PRIMARY KEY,
            conversation_id TEXT NOT NULL,
            label TEXT NOT NULL,
            snapshot_ref TEXT NOT NULL,
            files_changed INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_git_checkpoints_conv
            ON git_checkpoints (conversation_id, created_at DESC);

        CREATE TABLE IF NOT EXISTS workflow_states (
            conversation_id TEXT PRIMARY KEY,
            stage TEXT NOT NULL DEFAULT 'plan',
            summary TEXT NOT NULL DEFAULT '',
            steps_json TEXT NOT NULL DEFAULT '[]',
            grounding_warnings_json TEXT NOT NULL DEFAULT '[]',
            read_files_json TEXT NOT NULL DEFAULT '[]',
            verified_commands_json TEXT NOT NULL DEFAULT '[]',
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS terminal_history (
            exec_id TEXT PRIMARY KEY,
            conversation_id TEXT,
            cwd TEXT NOT NULL,
            command TEXT NOT NULL,
            exit_code INTEGER NOT NULL,
            stdout TEXT NOT NULL DEFAULT '',
            stderr TEXT NOT NULL DEFAULT '',
            offloaded_ref_id TEXT,
            duration_ms INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_terminal_history_conv
            ON terminal_history (conversation_id, created_at DESC);",
    )
    .db()?;

    for (table, col, ddl) in [
        (
            "global_config",
            "default_permission_mode",
            "ALTER TABLE global_config ADD COLUMN default_permission_mode TEXT NOT NULL DEFAULT 'supervised'",
        ),
        (
            "global_config",
            "command_allow_prefixes_json",
            "ALTER TABLE global_config ADD COLUMN command_allow_prefixes_json TEXT NOT NULL DEFAULT '[]'",
        ),
        (
            "global_config",
            "command_deny_prefixes_json",
            "ALTER TABLE global_config ADD COLUMN command_deny_prefixes_json TEXT NOT NULL DEFAULT '[]'",
        ),
        (
            "global_config",
            "strict_grounding",
            "ALTER TABLE global_config ADD COLUMN strict_grounding INTEGER NOT NULL DEFAULT 0",
        ),
        (
            "conversations",
            "permission_mode",
            "ALTER TABLE conversations ADD COLUMN permission_mode TEXT NOT NULL DEFAULT 'supervised'",
        ),
        (
            "conversations",
            "workspace_root",
            "ALTER TABLE conversations ADD COLUMN workspace_root TEXT",
        ),
        (
            "conversations",
            "worktree_path",
            "ALTER TABLE conversations ADD COLUMN worktree_path TEXT",
        ),
        (
            "conversations",
            "worktree_branch",
            "ALTER TABLE conversations ADD COLUMN worktree_branch TEXT",
        ),
    ] {
        if !table_has_column(tx, table, col)? {
            tx.execute(ddl, []).db()?;
        }
    }

    Ok(())
}

fn table_has_column(tx: &Transaction<'_>, table: &str, col_name: &str) -> AppResult<bool> {
    let mut stmt = tx.prepare(&format!("PRAGMA table_info({table})")).db()?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .db()?;
    for row in rows {
        if row.db()? == col_name {
            return Ok(true);
        }
    }
    Ok(false)
}

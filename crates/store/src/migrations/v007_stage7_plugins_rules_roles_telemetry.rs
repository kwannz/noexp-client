use rusqlite::Transaction;

use crate::DbResultExt;
use kernel::AppResult;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS plugins (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            version TEXT NOT NULL,
            description TEXT NOT NULL,
            command TEXT NOT NULL,
            args_json TEXT NOT NULL DEFAULT '[]',
            entry_path TEXT NOT NULL,
            env_allowlist_json TEXT NOT NULL DEFAULT '[]',
            manifest_hash TEXT NOT NULL DEFAULT '',
            entry_hash TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'manifest_pending',
            last_error TEXT,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS plugin_tools (
            plugin_id TEXT NOT NULL,
            name TEXT NOT NULL,
            description TEXT NOT NULL,
            input_schema_json TEXT NOT NULL DEFAULT '{}',
            auto_approve INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (plugin_id, name),
            FOREIGN KEY (plugin_id) REFERENCES plugins(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS user_guard_rules (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            target TEXT NOT NULL,
            pattern TEXT NOT NULL,
            action TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS guard_rule_exceptions (
            id TEXT PRIMARY KEY,
            rule_id TEXT NOT NULL,
            scope TEXT NOT NULL,
            note TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_guard_rule_exceptions_rule
            ON guard_rule_exceptions (rule_id);

        CREATE TABLE IF NOT EXISTS custom_agent_roles (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            description TEXT NOT NULL,
            system_prompt TEXT NOT NULL,
            allowed_tools_json TEXT NOT NULL DEFAULT '[]',
            max_tool_steps INTEGER NOT NULL DEFAULT 8,
            max_duration_secs INTEGER NOT NULL DEFAULT 120,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS telemetry_config (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            mode TEXT NOT NULL DEFAULT 'off',
            endpoint TEXT NOT NULL DEFAULT '',
            updated_at TEXT NOT NULL
        );
        ",
    )
    .db()?;
    Ok(())
}

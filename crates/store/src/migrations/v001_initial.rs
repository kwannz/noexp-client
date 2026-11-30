use rusqlite::Transaction;

use super::table_has_column;
use crate::DbResultExt;
use kernel::AppResult;

pub fn apply(tx: &Transaction<'_>) -> AppResult<()> {
    tx.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS conversations (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            active_model TEXT NOT NULL,
            preset_id TEXT,
            root_message_id TEXT,
            rolling_summary TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS message_nodes (
            id TEXT PRIMARY KEY,
            conversation_id TEXT NOT NULL,
            parent_id TEXT,
            children_ids_json TEXT NOT NULL DEFAULT '[]',
            active_child_id TEXT,
            role TEXT NOT NULL,
            model TEXT,
            content TEXT NOT NULL,
            reasoning TEXT,
            reasoning_duration_ms INTEGER,
            muted_from_context INTEGER NOT NULL DEFAULT 0,
            attachments_json TEXT NOT NULL DEFAULT '[]',
            token_usage_json TEXT,
            created_at TEXT NOT NULL,
            FOREIGN KEY(conversation_id) REFERENCES conversations(id) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_message_nodes_conversation_id
            ON message_nodes(conversation_id);

        CREATE TABLE IF NOT EXISTS global_config (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            gateway_base_url TEXT NOT NULL,
            api_key TEXT NOT NULL,
            global_user_rules TEXT NOT NULL,
            balance_usd REAL NOT NULL,
            default_model TEXT NOT NULL,
            max_self_heal_retries INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS scenario_presets (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            subtitle TEXT NOT NULL,
            icon TEXT NOT NULL,
            system_prompt TEXT NOT NULL,
            enabled_tools_json TEXT NOT NULL,
            default_model TEXT NOT NULL,
            sort_order INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS offloaded_refs (
            ref_id TEXT PRIMARY KEY,
            source TEXT NOT NULL,
            preview TEXT NOT NULL,
            content TEXT NOT NULL,
            total_chars INTEGER NOT NULL,
            created_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS ssh_profiles (
            id TEXT PRIMARY KEY,
            label TEXT NOT NULL,
            host TEXT NOT NULL,
            port INTEGER NOT NULL DEFAULT 22,
            username TEXT NOT NULL,
            identity_file TEXT,
            read_only_mode INTEGER NOT NULL DEFAULT 1,
            status TEXT NOT NULL DEFAULT 'disconnected',
            last_error TEXT,
            updated_at TEXT NOT NULL
        );
        ",
    )
    .db()?;

    if !table_has_column(tx, "message_nodes", "reasoning_duration_ms")? {
        tx.execute(
            "ALTER TABLE message_nodes ADD COLUMN reasoning_duration_ms INTEGER",
            [],
        )
        .db()?;
    }

    Ok(())
}

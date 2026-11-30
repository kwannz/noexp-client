use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::DbResultExt;
use kernel::{AppError, AppResult, GlobalConfig, ScenarioPreset};
use crate::presets::default_presets;

#[derive(Clone)]
pub struct SqliteStore {
    conn: Arc<Mutex<Connection>>,
}

impl SqliteStore {
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path_ref).db()?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.configure_pragmas(false)?;
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_in_memory() -> AppResult<Self> {
        let conn = Connection::open_in_memory().db()?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.configure_pragmas(true)?;
        store.init_schema()?;
        Ok(store)
    }

    pub(super) fn lock_conn(&self) -> AppResult<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|e| AppError::Storage(format!("Database mutex poisoned: {e}")))
    }

    fn configure_pragmas(&self, in_memory: bool) -> AppResult<()> {
        let conn = self.lock_conn()?;
        if !in_memory {
            conn.pragma_update(None, "journal_mode", "WAL").db()?;
        }
        conn.pragma_update(None, "foreign_keys", "ON").db()?;
        conn.pragma_update(None, "busy_timeout", 5000).db()?;
        Ok(())
    }

    pub fn init_schema(&self) -> AppResult<()> {
        let conn = self.lock_conn()?;
        conn.execute_batch(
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
        ).db()?;

        // Safe migration for pre-existing databases lacking reasoning_duration_ms.
        let has_duration_col: bool = {
            let mut stmt = conn.prepare("PRAGMA table_info(message_nodes)").db()?;
            let cols = stmt.query_map([], |row| row.get::<_, String>(1)).db()?;
            let mut found = false;
            for col in cols {
                if col.db()? == "reasoning_duration_ms" {
                    found = true;
                    break;
                }
            }
            found
        };
        if !has_duration_col {
            conn.execute(
                "ALTER TABLE message_nodes ADD COLUMN reasoning_duration_ms INTEGER",
                [],
            ).db()?;
        }

        let config_exists: i64 = conn.query_row(
            "SELECT COUNT(*) FROM global_config WHERE id = 1",
            [],
            |row| row.get(0),
        ).db()?;
        if config_exists == 0 {
            let defaults = GlobalConfig::default();
            conn.execute(
                "INSERT INTO global_config (
                    id, gateway_base_url, api_key, global_user_rules,
                    balance_usd, default_model, max_self_heal_retries
                ) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    defaults.gateway_base_url,
                    defaults.api_key,
                    defaults.global_user_rules,
                    defaults.balance_usd,
                    defaults.default_model,
                    defaults.max_self_heal_retries,
                ],
            ).db()?;
        }

        let preset_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM scenario_presets", [], |row| row.get(0)).db()?;
        if preset_count == 0 {
            for (idx, preset) in default_presets().iter().enumerate() {
                let tools_json = serde_json::to_string(&preset.enabled_tools)?;
                conn.execute(
                    "INSERT INTO scenario_presets (
                        id, title, subtitle, icon, system_prompt,
                        enabled_tools_json, default_model, sort_order
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        preset.id,
                        preset.title,
                        preset.subtitle,
                        preset.icon,
                        preset.system_prompt,
                        tools_json,
                        preset.default_model,
                        idx as i64,
                    ],
                ).db()?;
            }
        }

        Ok(())
    }

    pub fn get_config(&self) -> AppResult<GlobalConfig> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT gateway_base_url, api_key, global_user_rules,
                    balance_usd, default_model, max_self_heal_retries
             FROM global_config WHERE id = 1",
            [],
            |row| {
                let api_key: String = row.get(1)?;
                let secret = kernel::Secret::new(api_key.clone());
                let has_api_key = !secret.is_empty();
                let api_key_hint = secret.masked_hint();
                Ok(GlobalConfig {
                    gateway_base_url: row.get(0)?,
                    api_key,
                    has_api_key,
                    api_key_hint,
                    keychain_degraded: false,
                    global_user_rules: row.get(2)?,
                    balance_usd: row.get(3)?,
                    default_model: row.get(4)?,
                    max_self_heal_retries: row.get(5)?,
                })
            },
        )
        .db()
    }

    pub fn save_config(&self, config: &GlobalConfig) -> AppResult<GlobalConfig> {
        let normalized_url = config.gateway_base_url.trim().trim_end_matches('/');
        if normalized_url.is_empty() {
            return Err(AppError::InvalidInput(
                "gatewayBaseUrl cannot be empty".to_string(),
            ));
        }
        let lower_url = normalized_url.to_ascii_lowercase();
        if !(lower_url.starts_with("http://") || lower_url.starts_with("https://")) {
            return Err(AppError::InvalidInput(
                "gatewayBaseUrl must start with http:// or https://".to_string(),
            ));
        }
        if config.default_model.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "defaultModel cannot be empty".to_string(),
            ));
        }
        if !config.balance_usd.is_finite() || config.balance_usd < 0.0 {
            return Err(AppError::InvalidInput(
                "balanceUsd must be a non-negative finite number".to_string(),
            ));
        }

        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE global_config
             SET gateway_base_url = ?1,
                 api_key = ?2,
                 global_user_rules = ?3,
                 balance_usd = ?4,
                 default_model = ?5,
                 max_self_heal_retries = ?6
             WHERE id = 1",
            params![
                normalized_url,
                config.api_key,
                config.global_user_rules,
                config.balance_usd,
                config.default_model.trim(),
                config.max_self_heal_retries,
            ],
        ).db()?;
        drop(conn);
        self.get_config()
    }

    pub fn deduct_balance(&self, amount_usd: f64) -> AppResult<f64> {
        if !amount_usd.is_finite() || amount_usd < 0.0 {
            return Err(AppError::InvalidInput(
                "deduction amount must be a non-negative finite number".to_string(),
            ));
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction().db()?;
        let current: f64 = tx.query_row(
            "SELECT balance_usd FROM global_config WHERE id = 1",
            [],
            |row| row.get(0),
        ).db()?;
        let updated = (current - amount_usd).max(0.0);
        tx.execute(
            "UPDATE global_config SET balance_usd = ?1 WHERE id = 1",
            params![updated],
        ).db()?;
        tx.commit().db()?;
        Ok(updated)
    }

    pub fn list_presets(&self) -> AppResult<Vec<ScenarioPreset>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model
             FROM scenario_presets
             ORDER BY sort_order ASC, id ASC",
        ).db()?;
        let rows = stmt.query_map([], row_to_preset).db()?;
        let mut presets = Vec::new();
        for row in rows {
            presets.push(row.db()?);
        }
        Ok(presets)
    }

    pub fn get_preset(&self, preset_id: &str) -> AppResult<Option<ScenarioPreset>> {
        let conn = self.lock_conn()?;
        let preset = conn
            .query_row(
                "SELECT id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model
                 FROM scenario_presets
                 WHERE id = ?1",
                params![preset_id],
                row_to_preset,
            )
            .optional().db()?;
        Ok(preset)
    }
}

fn row_to_preset(row: &Row<'_>) -> rusqlite::Result<ScenarioPreset> {
    let tools_json: String = row.get(5)?;
    let enabled_tools: Vec<String> = serde_json::from_str(&tools_json).unwrap_or_default();
    Ok(ScenarioPreset {
        id: row.get(0)?,
        title: row.get(1)?,
        subtitle: row.get(2)?,
        icon: row.get(3)?,
        system_prompt: row.get(4)?,
        enabled_tools,
        default_model: row.get(6)?,
    })
}

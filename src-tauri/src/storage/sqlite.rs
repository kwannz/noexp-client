use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Row};
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::models::{
    default_presets, default_ssh_profiles, Attachment, Conversation, GlobalConfig, MessageNode,
    MessageRole, OffloadedRef, ScenarioPreset, SshProfile, SshStatus, TokenUsage,
};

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
        let conn = Connection::open(path_ref)?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.configure_pragmas(false)?;
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_in_memory() -> AppResult<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.configure_pragmas(true)?;
        store.init_schema()?;
        Ok(store)
    }

    fn lock_conn(&self) -> AppResult<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|e| AppError::Storage(format!("Database mutex poisoned: {e}")))
    }

    fn configure_pragmas(&self, in_memory: bool) -> AppResult<()> {
        let conn = self.lock_conn()?;
        if !in_memory {
            conn.pragma_update(None, "journal_mode", "WAL")?;
        }
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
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
        )?;

        // Safe migration for pre-existing databases lacking reasoning_duration_ms.
        let has_duration_col: bool = {
            let mut stmt = conn.prepare("PRAGMA table_info(message_nodes)")?;
            let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
            let mut found = false;
            for col in cols {
                if col? == "reasoning_duration_ms" {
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
            )?;
        }

        let config_exists: i64 = conn.query_row(
            "SELECT COUNT(*) FROM global_config WHERE id = 1",
            [],
            |row| row.get(0),
        )?;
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
            )?;
        }

        let preset_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM scenario_presets", [], |row| row.get(0))?;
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
                )?;
            }
        }

        let ssh_count: i64 =
            conn.query_row("SELECT COUNT(*) FROM ssh_profiles", [], |row| row.get(0))?;
        if ssh_count == 0 {
            let now = Utc::now().to_rfc3339();
            for profile in default_ssh_profiles() {
                conn.execute(
                    "INSERT INTO ssh_profiles (
                        id, label, host, port, username, identity_file,
                        read_only_mode, status, last_error, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        profile.id,
                        profile.label,
                        profile.host,
                        i64::from(profile.port),
                        profile.username,
                        profile.identity_file,
                        if profile.read_only_mode { 1_i64 } else { 0_i64 },
                        profile.status.as_str(),
                        profile.last_error,
                        now,
                    ],
                )?;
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
                Ok(GlobalConfig {
                    gateway_base_url: row.get(0)?,
                    api_key: row.get(1)?,
                    global_user_rules: row.get(2)?,
                    balance_usd: row.get(3)?,
                    default_model: row.get(4)?,
                    max_self_heal_retries: row.get(5)?,
                })
            },
        )
        .map_err(AppError::from)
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
        )?;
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
        let tx = conn.transaction()?;
        let current: f64 = tx.query_row(
            "SELECT balance_usd FROM global_config WHERE id = 1",
            [],
            |row| row.get(0),
        )?;
        let updated = (current - amount_usd).max(0.0);
        tx.execute(
            "UPDATE global_config SET balance_usd = ?1 WHERE id = 1",
            params![updated],
        )?;
        tx.commit()?;
        Ok(updated)
    }

    pub fn list_presets(&self) -> AppResult<Vec<ScenarioPreset>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model
             FROM scenario_presets
             ORDER BY sort_order ASC, id ASC",
        )?;
        let rows = stmt.query_map([], row_to_preset)?;
        let mut presets = Vec::new();
        for row in rows {
            presets.push(row?);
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
            .optional()?;
        Ok(preset)
    }

    pub fn create_conversation(
        &self,
        title: Option<String>,
        active_model: Option<String>,
        preset_id: Option<String>,
    ) -> AppResult<Conversation> {
        let config = self.get_config()?;
        let preset = match preset_id.as_deref() {
            Some(pid) if !pid.trim().is_empty() => self.get_preset(pid)?,
            _ => None,
        };

        let resolved_title = title
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                preset
                    .as_ref()
                    .map(|p| p.title.clone())
                    .unwrap_or_else(|| "New Conversation".to_string())
            });

        let resolved_model = active_model
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty())
            .or_else(|| preset.as_ref().map(|p| p.default_model.clone()))
            .unwrap_or(config.default_model);

        let now = Utc::now().to_rfc3339();
        let conversation = Conversation {
            id: Uuid::new_v4().to_string(),
            title: resolved_title,
            active_model: resolved_model,
            preset_id: preset.map(|p| p.id),
            root_message_id: None,
            rolling_summary: None,
            created_at: now.clone(),
            updated_at: now,
        };

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO conversations (
                id, title, active_model, preset_id, root_message_id,
                rolling_summary, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                conversation.id,
                conversation.title,
                conversation.active_model,
                conversation.preset_id,
                conversation.root_message_id,
                conversation.rolling_summary,
                conversation.created_at,
                conversation.updated_at,
            ],
        )?;
        Ok(conversation)
    }

    pub fn list_conversations(&self, query: Option<&str>) -> AppResult<Vec<Conversation>> {
        let conn = self.lock_conn()?;
        let trimmed = query.map(str::trim).filter(|q| !q.is_empty());

        let mut conversations = Vec::new();
        if let Some(q) = trimmed {
            let pattern = format!("%{}%", q.to_lowercase());
            let mut stmt = conn.prepare(
                "SELECT DISTINCT c.id, c.title, c.active_model, c.preset_id,
                        c.root_message_id, c.rolling_summary, c.created_at, c.updated_at
                 FROM conversations c
                 LEFT JOIN message_nodes m ON m.conversation_id = c.id
                 WHERE LOWER(c.title) LIKE ?1
                    OR LOWER(COALESCE(m.content, '')) LIKE ?1
                 ORDER BY c.updated_at DESC, c.created_at DESC",
            )?;
            let rows = stmt.query_map(params![pattern], row_to_conversation)?;
            for row in rows {
                conversations.push(row?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, title, active_model, preset_id,
                        root_message_id, rolling_summary, created_at, updated_at
                 FROM conversations
                 ORDER BY updated_at DESC, created_at DESC",
            )?;
            let rows = stmt.query_map([], row_to_conversation)?;
            for row in rows {
                conversations.push(row?);
            }
        }
        Ok(conversations)
    }

    pub fn get_conversation(&self, conversation_id: &str) -> AppResult<Conversation> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT id, title, active_model, preset_id,
                    root_message_id, rolling_summary, created_at, updated_at
             FROM conversations WHERE id = ?1",
            params![conversation_id],
            row_to_conversation,
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("Conversation not found: {conversation_id}")))
    }

    pub fn update_conversation_meta(
        &self,
        conversation_id: &str,
        title: Option<&str>,
        active_model: Option<&str>,
        preset_id: Option<Option<&str>>,
        rolling_summary: Option<Option<&str>>,
    ) -> AppResult<Conversation> {
        let mut conv = self.get_conversation(conversation_id)?;
        if let Some(t) = title {
            let clean = t.trim();
            if !clean.is_empty() {
                conv.title = clean.to_string();
            }
        }
        if let Some(m) = active_model {
            let clean = m.trim();
            if !clean.is_empty() {
                conv.active_model = clean.to_string();
            }
        }
        if let Some(p) = preset_id {
            conv.preset_id = p.map(ToString::to_string);
        }
        if let Some(s) = rolling_summary {
            conv.rolling_summary = s.map(ToString::to_string);
        }
        conv.updated_at = Utc::now().to_rfc3339();

        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE conversations
             SET title = ?1,
                 active_model = ?2,
                 preset_id = ?3,
                 rolling_summary = ?4,
                 updated_at = ?5
             WHERE id = ?6",
            params![
                conv.title,
                conv.active_model,
                conv.preset_id,
                conv.rolling_summary,
                conv.updated_at,
                conv.id,
            ],
        )?;
        Ok(conv)
    }

    pub fn rename_conversation(
        &self,
        conversation_id: &str,
        title: &str,
    ) -> AppResult<Conversation> {
        let clean = title.trim();
        if clean.is_empty() {
            return Err(AppError::InvalidInput(
                "Conversation title cannot be empty".to_string(),
            ));
        }
        self.update_conversation_meta(conversation_id, Some(clean), None, None, None)
    }

    pub fn update_conversation_model(
        &self,
        conversation_id: &str,
        model: &str,
    ) -> AppResult<Conversation> {
        let clean = model.trim();
        if clean.is_empty() {
            return Err(AppError::InvalidInput(
                "Model ID cannot be empty".to_string(),
            ));
        }
        self.update_conversation_meta(conversation_id, None, Some(clean), None, None)
    }

    pub fn update_conversation_preset(
        &self,
        conversation_id: &str,
        preset_id: Option<&str>,
    ) -> AppResult<Conversation> {
        let normalized = preset_id.map(str::trim).filter(|s| !s.is_empty());
        if let Some(pid) = normalized {
            if self.get_preset(pid)?.is_none() {
                return Err(AppError::NotFound(format!("Preset not found: {pid}")));
            }
        }
        self.update_conversation_meta(conversation_id, None, None, Some(normalized), None)
    }

    pub fn update_conversation_rolling_summary(
        &self,
        conversation_id: &str,
        summary: Option<&str>,
    ) -> AppResult<Conversation> {
        let normalized = summary.map(str::trim).filter(|s| !s.is_empty());
        self.update_conversation_meta(conversation_id, None, None, None, Some(normalized))
    }

    pub fn delete_conversation(&self, conversation_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn.execute(
            "DELETE FROM conversations WHERE id = ?1",
            params![conversation_id],
        )?;
        Ok(affected > 0)
    }

    pub fn insert_message_node(&self, node: &MessageNode) -> AppResult<MessageNode> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        let existing_root: Option<Option<String>> = tx
            .query_row(
                "SELECT root_message_id FROM conversations WHERE id = ?1",
                params![node.conversation_id],
                |row| row.get(0),
            )
            .optional()?;
        let existing_root = existing_root.ok_or_else(|| {
            AppError::NotFound(format!("Conversation not found: {}", node.conversation_id))
        })?;

        let children_json = serde_json::to_string(&node.children_ids)?;
        let attachments_json = serde_json::to_string(&node.attachments)?;
        let token_usage_json = match &node.token_usage {
            Some(usage) => Some(serde_json::to_string(usage)?),
            None => None,
        };
        let duration_i64 = node.reasoning_duration_ms.map(|d| d as i64);

        tx.execute(
            "INSERT INTO message_nodes (
                id, conversation_id, parent_id, children_ids_json, active_child_id,
                role, model, content, reasoning, reasoning_duration_ms, muted_from_context,
                attachments_json, token_usage_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                node.id,
                node.conversation_id,
                node.parent_id,
                children_json,
                node.active_child_id,
                node.role.as_str(),
                node.model,
                node.content,
                node.reasoning,
                duration_i64,
                if node.muted_from_context { 1_i64 } else { 0_i64 },
                attachments_json,
                token_usage_json,
                node.created_at,
            ],
        )?;

        let now = Utc::now().to_rfc3339();
        if let Some(parent_id) = &node.parent_id {
            let parent_row: Option<(String, String)> = tx
                .query_row(
                    "SELECT conversation_id, children_ids_json
                     FROM message_nodes WHERE id = ?1",
                    params![parent_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;

            let (parent_conv_id, parent_children_json) = parent_row.ok_or_else(|| {
                AppError::NotFound(format!("Parent message not found: {parent_id}"))
            })?;

            if parent_conv_id != node.conversation_id {
                return Err(AppError::InvalidInput(
                    "Parent message belongs to a different conversation".to_string(),
                ));
            }

            let mut children: Vec<String> = serde_json::from_str(&parent_children_json)?;
            if !children.iter().any(|c| c == &node.id) {
                children.push(node.id.clone());
            }
            let updated_children_json = serde_json::to_string(&children)?;
            tx.execute(
                "UPDATE message_nodes
                 SET children_ids_json = ?1, active_child_id = ?2
                 WHERE id = ?3",
                params![updated_children_json, node.id, parent_id],
            )?;
            tx.execute(
                "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
                params![now, node.conversation_id],
            )?;
        } else if existing_root.is_none() {
            tx.execute(
                "UPDATE conversations
                 SET root_message_id = ?1, updated_at = ?2
                 WHERE id = ?3",
                params![node.id, now, node.conversation_id],
            )?;
        } else {
            tx.execute(
                "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
                params![now, node.conversation_id],
            )?;
        }

        tx.commit()?;
        Ok(node.clone())
    }

    pub fn update_message_content_and_usage(
        &self,
        message_id: &str,
        content: &str,
        reasoning: Option<&str>,
        token_usage: Option<&TokenUsage>,
    ) -> AppResult<MessageNode> {
        let token_usage_json = match token_usage {
            Some(usage) => Some(serde_json::to_string(usage)?),
            None => None,
        };
        let now = Utc::now().to_rfc3339();

        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        let conv_id: Option<String> = tx
            .query_row(
                "SELECT conversation_id FROM message_nodes WHERE id = ?1",
                params![message_id],
                |row| row.get(0),
            )
            .optional()?;
        let conv_id = conv_id
            .ok_or_else(|| AppError::NotFound(format!("Message not found: {message_id}")))?;

        tx.execute(
            "UPDATE message_nodes
             SET content = ?1, reasoning = ?2, token_usage_json = ?3
             WHERE id = ?4",
            params![content, reasoning, token_usage_json, message_id],
        )?;
        tx.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, conv_id],
        )?;
        tx.commit()?;
        drop(conn);

        self.get_message_node(message_id)
    }

    pub fn update_message_reasoning_duration(
        &self,
        message_id: &str,
        duration_ms: Option<u64>,
    ) -> AppResult<MessageNode> {
        let duration_i64 = duration_ms.map(|d| d as i64);
        let conn = self.lock_conn()?;
        let affected = conn.execute(
            "UPDATE message_nodes SET reasoning_duration_ms = ?1 WHERE id = ?2",
            params![duration_i64, message_id],
        )?;
        drop(conn);
        if affected == 0 {
            return Err(AppError::NotFound(format!(
                "Message not found: {message_id}"
            )));
        }
        self.get_message_node(message_id)
    }

    pub fn get_message_node(&self, message_id: &str) -> AppResult<MessageNode> {
        let conn = self.lock_conn()?;
        let row = conn
            .query_row(
                "SELECT id, conversation_id, parent_id, children_ids_json, active_child_id,
                        role, model, content, reasoning, reasoning_duration_ms,
                        muted_from_context, attachments_json, token_usage_json, created_at
                 FROM message_nodes WHERE id = ?1",
                params![message_id],
                row_to_raw_message,
            )
            .optional()?
            .ok_or_else(|| AppError::NotFound(format!("Message not found: {message_id}")))?;
        raw_message_to_node(row)
    }

    pub fn get_conversation_nodes(&self, conversation_id: &str) -> AppResult<Vec<MessageNode>> {
        let _ = self.get_conversation(conversation_id)?;
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, conversation_id, parent_id, children_ids_json, active_child_id,
                    role, model, content, reasoning, reasoning_duration_ms,
                    muted_from_context, attachments_json, token_usage_json, created_at
             FROM message_nodes
             WHERE conversation_id = ?1
             ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map(params![conversation_id], row_to_raw_message)?;
        let mut nodes = Vec::new();
        for row in rows {
            nodes.push(raw_message_to_node(row?)?);
        }
        Ok(nodes)
    }

    pub fn set_active_child(
        &self,
        conversation_id: &str,
        parent_id: &str,
        child_id: &str,
    ) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        let parent_row: Option<(String, String)> = tx
            .query_row(
                "SELECT conversation_id, children_ids_json
                 FROM message_nodes WHERE id = ?1",
                params![parent_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (parent_conv, children_json) = parent_row
            .ok_or_else(|| AppError::NotFound(format!("Parent message not found: {parent_id}")))?;
        if parent_conv != conversation_id {
            return Err(AppError::InvalidInput(
                "Parent message does not belong to specified conversation".to_string(),
            ));
        }

        let children: Vec<String> = serde_json::from_str(&children_json)?;
        if !children.iter().any(|c| c == child_id) {
            return Err(AppError::InvalidInput(format!(
                "Child message {child_id} is not a child of {parent_id}"
            )));
        }

        let now = Utc::now().to_rfc3339();
        tx.execute(
            "UPDATE message_nodes SET active_child_id = ?1 WHERE id = ?2",
            params![child_id, parent_id],
        )?;
        tx.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, conversation_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_message_muted(
        &self,
        conversation_id: &str,
        message_id: &str,
        muted: bool,
    ) -> AppResult<MessageNode> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction()?;

        let existing_conv: Option<String> = tx
            .query_row(
                "SELECT conversation_id FROM message_nodes WHERE id = ?1",
                params![message_id],
                |row| row.get(0),
            )
            .optional()?;
        let existing_conv = existing_conv
            .ok_or_else(|| AppError::NotFound(format!("Message not found: {message_id}")))?;
        if existing_conv != conversation_id {
            return Err(AppError::InvalidInput(
                "Message does not belong to specified conversation".to_string(),
            ));
        }

        let now = Utc::now().to_rfc3339();
        tx.execute(
            "UPDATE message_nodes SET muted_from_context = ?1 WHERE id = ?2",
            params![if muted { 1_i64 } else { 0_i64 }, message_id],
        )?;
        tx.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![now, conversation_id],
        )?;
        tx.commit()?;
        drop(conn);

        self.get_message_node(message_id)
    }

    // --- Offloaded Refs Store ---

    pub fn save_offloaded_ref(&self, entry: &OffloadedRef) -> AppResult<OffloadedRef> {
        if entry.ref_id.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "OffloadedRef ref_id cannot be empty".to_string(),
            ));
        }
        let created_at = if entry.created_at.trim().is_empty() {
            Utc::now().to_rfc3339()
        } else {
            entry.created_at.clone()
        };
        let total_chars = if entry.total_chars > 0 {
            entry.total_chars
        } else {
            entry.content.chars().count()
        };
        let saved = OffloadedRef {
            ref_id: entry.ref_id.trim().to_string(),
            source: entry.source.clone(),
            preview: entry.preview.clone(),
            content: entry.content.clone(),
            total_chars,
            created_at,
        };
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR REPLACE INTO offloaded_refs (
                ref_id, source, preview, content, total_chars, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                saved.ref_id,
                saved.source,
                saved.preview,
                saved.content,
                saved.total_chars as i64,
                saved.created_at,
            ],
        )?;
        Ok(saved)
    }

    pub fn get_offloaded_ref(&self, ref_id: &str) -> AppResult<OffloadedRef> {
        let conn = self.lock_conn()?;
        conn.query_row(
            "SELECT ref_id, source, preview, content, total_chars, created_at
             FROM offloaded_refs WHERE ref_id = ?1",
            params![ref_id],
            |row| {
                let total_chars_i64: i64 = row.get(4)?;
                Ok(OffloadedRef {
                    ref_id: row.get(0)?,
                    source: row.get(1)?,
                    preview: row.get(2)?,
                    content: row.get(3)?,
                    total_chars: total_chars_i64.max(0) as usize,
                    created_at: row.get(5)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("Offloaded ref not found: {ref_id}")))
    }

    pub fn count_offloaded_refs(&self) -> AppResult<usize> {
        let conn = self.lock_conn()?;
        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM offloaded_refs", [], |row| row.get(0))?;
        Ok(count.max(0) as usize)
    }

    // --- SSH Profiles CRUD ---

    pub fn list_ssh_profiles(&self) -> AppResult<Vec<SshProfile>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, label, host, port, username, identity_file,
                    read_only_mode, status, last_error, updated_at
             FROM ssh_profiles
             ORDER BY label ASC, id ASC",
        )?;
        let rows = stmt.query_map([], row_to_raw_ssh_profile)?;
        let mut profiles = Vec::new();
        for row in rows {
            profiles.push(raw_ssh_to_profile(row?)?);
        }
        Ok(profiles)
    }

    pub fn get_ssh_profile(&self, profile_id: &str) -> AppResult<SshProfile> {
        let conn = self.lock_conn()?;
        let raw = conn
            .query_row(
                "SELECT id, label, host, port, username, identity_file,
                        read_only_mode, status, last_error, updated_at
                 FROM ssh_profiles WHERE id = ?1",
                params![profile_id],
                row_to_raw_ssh_profile,
            )
            .optional()?
            .ok_or_else(|| AppError::NotFound(format!("SSH profile not found: {profile_id}")))?;
        raw_ssh_to_profile(raw)
    }

    pub fn save_ssh_profile(&self, profile: &SshProfile) -> AppResult<SshProfile> {
        let host = profile.host.trim();
        let username = profile.username.trim();
        if host.is_empty() {
            return Err(AppError::InvalidInput("SSH host cannot be empty".to_string()));
        }
        if username.is_empty() {
            return Err(AppError::InvalidInput(
                "SSH username cannot be empty".to_string(),
            ));
        }
        if profile.port == 0 {
            return Err(AppError::InvalidInput(
                "SSH port must be between 1 and 65535".to_string(),
            ));
        }
        let id = if profile.id.trim().is_empty() {
            Uuid::new_v4().to_string()
        } else {
            profile.id.trim().to_string()
        };
        let label = if profile.label.trim().is_empty() {
            format!("{username}@{host}")
        } else {
            profile.label.trim().to_string()
        };
        let identity_file = profile
            .identity_file
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let now = Utc::now().to_rfc3339();

        let saved = SshProfile {
            id,
            label,
            host: host.to_string(),
            port: profile.port,
            username: username.to_string(),
            identity_file,
            read_only_mode: profile.read_only_mode,
            status: profile.status,
            last_error: profile.last_error.clone(),
            updated_at: now,
        };

        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR REPLACE INTO ssh_profiles (
                id, label, host, port, username, identity_file,
                read_only_mode, status, last_error, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                saved.id,
                saved.label,
                saved.host,
                i64::from(saved.port),
                saved.username,
                saved.identity_file,
                if saved.read_only_mode { 1_i64 } else { 0_i64 },
                saved.status.as_str(),
                saved.last_error,
                saved.updated_at,
            ],
        )?;
        Ok(saved)
    }

    pub fn update_ssh_profile_status(
        &self,
        profile_id: &str,
        status: SshStatus,
        read_only_mode: Option<bool>,
        last_error: Option<&str>,
    ) -> AppResult<SshProfile> {
        let mut profile = self.get_ssh_profile(profile_id)?;
        profile.status = status;
        if let Some(ro) = read_only_mode {
            profile.read_only_mode = ro;
        }
        profile.last_error = last_error.map(ToString::to_string);
        self.save_ssh_profile(&profile)
    }

    pub fn delete_ssh_profile(&self, profile_id: &str) -> AppResult<bool> {
        let conn = self.lock_conn()?;
        let affected = conn.execute(
            "DELETE FROM ssh_profiles WHERE id = ?1",
            params![profile_id],
        )?;
        Ok(affected > 0)
    }
}

struct RawMessageRow {
    id: String,
    conversation_id: String,
    parent_id: Option<String>,
    children_ids_json: String,
    active_child_id: Option<String>,
    role: String,
    model: Option<String>,
    content: String,
    reasoning: Option<String>,
    reasoning_duration_ms: Option<i64>,
    muted_from_context: i64,
    attachments_json: String,
    token_usage_json: Option<String>,
    created_at: String,
}

fn row_to_raw_message(row: &Row<'_>) -> rusqlite::Result<RawMessageRow> {
    Ok(RawMessageRow {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        parent_id: row.get(2)?,
        children_ids_json: row.get(3)?,
        active_child_id: row.get(4)?,
        role: row.get(5)?,
        model: row.get(6)?,
        content: row.get(7)?,
        reasoning: row.get(8)?,
        reasoning_duration_ms: row.get(9)?,
        muted_from_context: row.get(10)?,
        attachments_json: row.get(11)?,
        token_usage_json: row.get(12)?,
        created_at: row.get(13)?,
    })
}

fn raw_message_to_node(raw: RawMessageRow) -> AppResult<MessageNode> {
    let children_ids: Vec<String> = serde_json::from_str(&raw.children_ids_json)?;
    let attachments: Vec<Attachment> = serde_json::from_str(&raw.attachments_json)?;
    let token_usage: Option<TokenUsage> = match raw.token_usage_json {
        Some(ref json) if !json.is_empty() => Some(serde_json::from_str(json)?),
        _ => None,
    };

    Ok(MessageNode {
        id: raw.id,
        conversation_id: raw.conversation_id,
        parent_id: raw.parent_id,
        children_ids,
        active_child_id: raw.active_child_id,
        role: MessageRole::parse(&raw.role)?,
        model: raw.model,
        content: raw.content,
        reasoning: raw.reasoning,
        reasoning_duration_ms: raw.reasoning_duration_ms.map(|v| v.max(0) as u64),
        muted_from_context: raw.muted_from_context != 0,
        attachments,
        token_usage,
        created_at: raw.created_at,
    })
}

struct RawSshProfileRow {
    id: String,
    label: String,
    host: String,
    port: i64,
    username: String,
    identity_file: Option<String>,
    read_only_mode: i64,
    status: String,
    last_error: Option<String>,
    updated_at: String,
}

fn row_to_raw_ssh_profile(row: &Row<'_>) -> rusqlite::Result<RawSshProfileRow> {
    Ok(RawSshProfileRow {
        id: row.get(0)?,
        label: row.get(1)?,
        host: row.get(2)?,
        port: row.get(3)?,
        username: row.get(4)?,
        identity_file: row.get(5)?,
        read_only_mode: row.get(6)?,
        status: row.get(7)?,
        last_error: row.get(8)?,
        updated_at: row.get(9)?,
    })
}

fn raw_ssh_to_profile(raw: RawSshProfileRow) -> AppResult<SshProfile> {
    Ok(SshProfile {
        id: raw.id,
        label: raw.label,
        host: raw.host,
        port: u16::try_from(raw.port).unwrap_or(22),
        username: raw.username,
        identity_file: raw.identity_file,
        read_only_mode: raw.read_only_mode != 0,
        status: SshStatus::parse(&raw.status)?,
        last_error: raw.last_error,
        updated_at: raw.updated_at,
    })
}

fn row_to_conversation(row: &Row<'_>) -> rusqlite::Result<Conversation> {
    Ok(Conversation {
        id: row.get(0)?,
        title: row.get(1)?,
        active_model: row.get(2)?,
        preset_id: row.get(3)?,
        root_message_id: row.get(4)?,
        rolling_summary: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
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

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Row};

use crate::builtin_skills::{default_skills, BUILTIN_SKILLS_VERSION};
use crate::secrets::{KeyringSecretStore, MemorySecretStore, SecretBackend, SecretBackendMode};
use crate::DbResultExt;
use kernel::{AppError, AppResult, GlobalConfig, Skill};

#[derive(Clone)]
pub struct SqliteStore {
    conn: Arc<Mutex<Connection>>,
    read_conn: Option<Arc<Mutex<Connection>>>,
    secrets: Arc<dyn SecretBackend>,
}

impl SqliteStore {
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let secrets: Arc<dyn SecretBackend> = Arc::new(KeyringSecretStore::for_db_path(path_ref)?);
        Self::open_with_secret_backend(path_ref, secrets)
    }

    pub fn open_with_secret_mode(
        path: impl AsRef<Path>,
        mode: SecretBackendMode,
    ) -> AppResult<Self> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let secrets: Arc<dyn SecretBackend> =
            Arc::new(KeyringSecretStore::for_db_path_with_mode(path_ref, mode)?);
        Self::open_with_secret_backend(path_ref, secrets)
    }

    pub fn open_with_secret_backend(
        path: impl AsRef<Path>,
        secrets: Arc<dyn SecretBackend>,
    ) -> AppResult<Self> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path_ref).db()?;
        let mut store = Self {
            conn: Arc::new(Mutex::new(conn)),
            read_conn: None,
            secrets,
        };
        store.configure_pragmas(false)?;
        store.init_schema()?;
        // Dedicated WAL read-only connection so concurrent readers never stall behind
        // active write transactions (Card 3.5).
        let read_flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let read_conn = Connection::open_with_flags(path_ref, read_flags).db()?;
        read_conn.pragma_update(None, "query_only", "ON").db()?;
        read_conn.pragma_update(None, "busy_timeout", 5000).db()?;
        read_conn.pragma_update(None, "cache_size", -16000).db()?;
        read_conn.pragma_update(None, "temp_store", "MEMORY").db()?;
        store.read_conn = Some(Arc::new(Mutex::new(read_conn)));
        Ok(store)
    }

    pub fn open_in_memory() -> AppResult<Self> {
        let conn = Connection::open_in_memory().db()?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
            read_conn: None,
            secrets: Arc::new(MemorySecretStore::default()),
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

    /// Locks the dedicated WAL read-only connection for file-backed databases, falling back
    /// to the primary connection for in-memory test databases.
    pub(super) fn lock_read_conn(&self) -> AppResult<MutexGuard<'_, Connection>> {
        match self.read_conn.as_ref() {
            Some(rc) => rc
                .lock()
                .map_err(|e| AppError::Storage(format!("Database read mutex poisoned: {e}"))),
            None => self.lock_conn(),
        }
    }

    fn configure_pragmas(&self, in_memory: bool) -> AppResult<()> {
        let conn = self.lock_conn()?;
        if !in_memory {
            conn.pragma_update(None, "journal_mode", "WAL").db()?;
            conn.pragma_update(None, "synchronous", "NORMAL").db()?;
            conn.pragma_update(None, "cache_size", -16000).db()?;
            conn.pragma_update(None, "temp_store", "MEMORY").db()?;
        }
        conn.pragma_update(None, "foreign_keys", "ON").db()?;
        conn.pragma_update(None, "busy_timeout", 5000).db()?;
        Ok(())
    }

    pub fn init_schema(&self) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        crate::migrations::run_migrations(&mut conn)?;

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
                    balance_usd, default_model, max_self_heal_retries,auxiliary_model,commit_model
                ) VALUES (1, ?1, '', ?2, ?3, ?4, ?5,?4,?4)",
                params![
                    defaults.gateway_base_url,
                    defaults.global_user_rules,
                    defaults.balance_usd,
                    defaults.default_model,
                    defaults.max_self_heal_retries,
                ],
            )
            .db()?;
        } else {
            // S-04: migrate any legacy plaintext gateway API key out of SQLite and scrub the column.
            let legacy_key: String = conn
                .query_row(
                    "SELECT api_key FROM global_config WHERE id = 1",
                    [],
                    |row| row.get(0),
                )
                .db()?;
            let trimmed_legacy = legacy_key.trim();
            if !trimmed_legacy.is_empty() {
                self.secrets.set_api_key(trimmed_legacy)?;
                conn.execute("UPDATE global_config SET api_key = '' WHERE id = 1", [])
                    .db()?;
                tracing::info!(
                    code = "STO-011",
                    keychain_degraded = self.secrets.is_degraded(),
                    "Migrated legacy plaintext gateway API key from SQLite to secret backend"
                );
            }
        }

        for (idx, preset) in default_skills().iter().enumerate() {
            let tools_json = serde_json::to_string(&preset.enabled_tools)?;
            let tags_json = serde_json::to_string(&preset.tags)?;
            let allowed_json = serde_json::to_string(&preset.allowed_tools)?;
            let checklist_json = serde_json::to_string(&preset.checklist)?;
            let cat_str = crate::skills::category_str(preset.category);
            let existing: Option<(i64, i64)> = conn
                .query_row(
                    "SELECT builtin_version, is_custom FROM scenario_presets WHERE id = ?1",
                    params![preset.id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .db()?;

            match existing {
                None => {
                    conn.execute(
                        "INSERT INTO scenario_presets (
                            id, title, subtitle, icon, system_prompt,
                            enabled_tools_json, default_model, sort_order,
                            builtin_version, is_custom,
                            category, tags_json, version, recommended_role,
                            allowed_tools_json, checklist_json
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 0, ?10, ?11, ?12, ?13, ?14, ?15)",
                        params![
                            preset.id,
                            preset.title,
                            preset.subtitle,
                            preset.icon,
                            preset.system_prompt,
                            tools_json,
                            preset.default_model,
                            idx as i64,
                            BUILTIN_SKILLS_VERSION,
                            cat_str,
                            tags_json,
                            preset.version,
                            preset.recommended_role.as_deref(),
                            allowed_json,
                            checklist_json,
                        ],
                    )
                    .db()?;
                }
                Some((ver, is_custom)) if is_custom == 0 && ver < BUILTIN_SKILLS_VERSION => {
                    conn.execute(
                        "UPDATE scenario_presets
                         SET title = ?2,
                             subtitle = ?3,
                             icon = ?4,
                             system_prompt = ?5,
                             enabled_tools_json = ?6,
                             default_model = ?7,
                             sort_order = ?8,
                             builtin_version = ?9,
                             category = ?10,
                             tags_json = ?11,
                             version = ?12,
                             recommended_role = ?13,
                             allowed_tools_json = ?14,
                             checklist_json = ?15
                         WHERE id = ?1 AND is_custom = 0",
                        params![
                            preset.id,
                            preset.title,
                            preset.subtitle,
                            preset.icon,
                            preset.system_prompt,
                            tools_json,
                            preset.default_model,
                            idx as i64,
                            BUILTIN_SKILLS_VERSION,
                            cat_str,
                            tags_json,
                            preset.version,
                            preset.recommended_role.as_deref(),
                            allowed_json,
                            checklist_json,
                        ],
                    )
                    .db()?;
                }
                Some(_) => {}
            }
        }

        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn schema_version(&self) -> AppResult<u32> {
        let conn = self.lock_conn()?;
        crate::migrations::current_schema_version(&conn)
    }

    #[cfg(test)]
    pub(crate) fn applied_migrations(&self) -> AppResult<Vec<(u32, String)>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare("SELECT version, name FROM schema_migrations ORDER BY version ASC")
            .db()?;
        let rows = stmt
            .query_map([], |row| Ok((row.get::<_, u32>(0)?, row.get::<_, String>(1)?)))
            .db()?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.db()?);
        }
        Ok(out)
    }

    pub fn get_config(&self) -> AppResult<GlobalConfig> {
        #[allow(clippy::manual_unwrap_or_default)]
        let stored_key = match self.secrets.get_api_key()? {
            Some(key) => key,
            None => String::new(),
        };
        self.load_config_row(stored_key)
    }

    /// Reads global config from SQLite using only the already-cached in-memory secret
    /// (never triggers an OS keychain or secret-file read). Used by `diagnose`.
    pub fn get_config_without_secret(&self) -> AppResult<GlobalConfig> {
        let cached_key = match self.secrets.get_cached_api_key() {
            Some(key) => key,
            None => String::new(),
        };
        self.load_config_row(cached_key)
    }

    /// Returns the recorded outcome of the most recent real secret/keychain operation
    /// without touching the OS keychain or reading a stale config flag.
    pub fn last_secret_op(&self) -> kernel::SecretLastOp {
        self.secrets.last_op()
    }

    fn load_config_row(&self, stored_key: String) -> AppResult<GlobalConfig> {
        let secret = kernel::Secret::new(stored_key.clone());
        let has_api_key = !secret.is_empty();
        let api_key_hint = secret.masked_hint();
        let keychain_degraded = self.secrets.is_degraded();

        let conn = self.lock_read_conn()?;
        conn.query_row(
            "SELECT gateway_base_url, global_user_rules,
                    balance_usd, default_model, max_self_heal_retries,
                    default_permission_mode, command_allow_prefixes_json,
                    command_deny_prefixes_json, strict_grounding,
                    auxiliary_model, commit_model, default_reasoning_effort, commit_style,
                    gateway_transport,gateway_migration_notice,gateway_key_needs_replacement
             FROM global_config WHERE id = 1",
            [],
            |row| {
                let perm_raw: String = row.get(5)?;
                let allow_raw: String = row.get(6)?;
                let deny_raw: String = row.get(7)?;
                let strict_i: i64 = row.get(8)?;
                let auxiliary_model: Option<String> = row
                    .get::<_, Option<String>>(9)?
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let commit_model: Option<String> = row
                    .get::<_, Option<String>>(10)?
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let commit_style_raw: String = row.get(12)?;
                let commit_style = {
                    let trimmed = commit_style_raw.trim();
                    if trimmed.is_empty() {
                        "repo_conventions".to_string()
                    } else {
                        trimmed.to_string()
                    }
                };
                let needs_key:bool=row.get(15)?;
                let transport:String=row.get(13)?;
                let gateway_transport=match transport.as_str() {
                    "websocket"=>kernel::GatewayTransport::Websocket, "http"=>kernel::GatewayTransport::Http,
                    other=>return Err(rusqlite::Error::FromSqlConversionFailure(13,rusqlite::types::Type::Text,
                        format!("Unsupported saved gateway transport {other}").into())),
                };
                Ok(GlobalConfig {
                    gateway_base_url: row.get(0)?,
                    gateway_transport, gateway_migration_notice:row.get(14)?,
                    api_key: if needs_key {String::new()} else {stored_key.clone()},
                    has_api_key:has_api_key && !needs_key,
                    api_key_hint:if needs_key {None} else {api_key_hint.clone()},
                    keychain_degraded,
                    global_user_rules: row.get(1)?,
                    balance_usd: row.get(2)?,
                    default_model: row.get(3)?,
                    max_self_heal_retries: row.get(4)?,
                    default_permission_mode: crate::workspace::parse_permission_mode(&perm_raw),
                    command_allow_prefixes: crate::skills::parse_str_list(
                        &allow_raw,
                        "global_config.command_allow_prefixes_json",
                    ),
                    command_deny_prefixes: crate::skills::parse_str_list(
                        &deny_raw,
                        "global_config.command_deny_prefixes_json",
                    ),
                    strict_grounding: strict_i != 0,
                    auxiliary_model,
                    commit_model,
                    default_reasoning_effort: crate::conversations::read_reasoning_effort(row, 11)?,
                    commit_style,
                })
            },
        )
        .db()
    }

    pub fn save_config(&self, config: &GlobalConfig) -> AppResult<GlobalConfig> {
        let normalized_url = config.gateway_base_url.trim().trim_end_matches('/');
        if normalized_url != kernel::DEFAULT_GATEWAY_URL {
            return Err(AppError::InvalidInput("Only the NOEXP model gateway is supported".into()));
        }
        for model in [Some(config.default_model.as_str()),config.auxiliary_model.as_deref(),config.commit_model.as_deref()].into_iter().flatten() {
            if model.trim()!=kernel::DEFAULT_MODEL_ID { return Err(AppError::InvalidInput("Only gpt-6.1-terra is supported".into())); }
        }
        if !config.balance_usd.is_finite() || config.balance_usd < 0.0 {
            return Err(AppError::InvalidInput(
                "balanceUsd must be a non-negative finite number".to_string(),
            ));
        }

        // S-04: Never persist plaintext API keys in SQLite.
        // - Non-empty `api_key`: store/replace in secret backend.
        // - Empty `api_key` + `has_api_key == false`: explicitly clear stored secret.
        // - Empty `api_key` + `has_api_key == true`: preserve existing secret when editing other settings.
        let pending_key:bool=self.lock_read_conn()?.query_row("SELECT gateway_key_needs_replacement FROM global_config WHERE id=1",[],|row|row.get(0)).db()?;
        let trimmed_key = config.api_key.trim();
        if !trimmed_key.is_empty() {
            self.secrets.set_api_key(trimmed_key)?;
        } else if !config.has_api_key && !pending_key {
            self.secrets.delete_api_key()?;
        }

        let allow_json = serde_json::to_string(&config.command_allow_prefixes)?;
        let deny_json = serde_json::to_string(&config.command_deny_prefixes)?;
        let perm_str = crate::workspace::permission_mode_str(config.default_permission_mode);
        let strict_i = if config.strict_grounding { 1 } else { 0 };
        let gateway_transport=match config.gateway_transport {
            kernel::GatewayTransport::Websocket=>"websocket", kernel::GatewayTransport::Http=>"http",
        };
        let effort_str =
            config.default_reasoning_effort.as_str();
        let commit_style = {
            let trimmed = config.commit_style.trim();
            if trimmed.is_empty() {
                "repo_conventions"
            } else {
                trimmed
            }
        };

        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE global_config
             SET gateway_base_url = ?1,
                 api_key = '',
                 global_user_rules = ?2,
                 balance_usd = ?3,
                 default_model = ?4,
                 max_self_heal_retries = ?5,
                 default_permission_mode = ?6,
                 command_allow_prefixes_json = ?7,
                 command_deny_prefixes_json = ?8,
                 strict_grounding = ?9,
                 auxiliary_model = ?10,
                 commit_model = ?11,
                 default_reasoning_effort = ?12,
                 commit_style = ?13, gateway_transport = ?14,
                 gateway_migration_notice = ?15 OR (gateway_key_needs_replacement AND NOT ?16),
                 gateway_key_needs_replacement = gateway_key_needs_replacement AND NOT ?16
             WHERE id = 1",
            params![
                normalized_url,
                config.global_user_rules,
                config.balance_usd,
                config.default_model.trim(),
                config.max_self_heal_retries,
                perm_str,
                allow_json,
                deny_json,
                strict_i,
                kernel::DEFAULT_MODEL_ID,
                kernel::DEFAULT_MODEL_ID,
                effort_str,
                commit_style,gateway_transport,config.gateway_migration_notice,!trimmed_key.is_empty(),
            ],
        )
        .db()?;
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

    pub fn list_skills(&self) -> AppResult<Vec<Skill>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model,
                    category, tags_json, version, recommended_role, allowed_tools_json,
                    checklist_json, usage_count, updated_at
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

    pub fn get_skill(&self, preset_id: &str) -> AppResult<Option<Skill>> {
        let conn = self.lock_conn()?;
        let preset = conn
            .query_row(
                "SELECT id, title, subtitle, icon, system_prompt, enabled_tools_json, default_model,
                        category, tags_json, version, recommended_role, allowed_tools_json,
                        checklist_json, usage_count, updated_at
                 FROM scenario_presets
                 WHERE id = ?1",
                params![preset_id],
                row_to_preset,
            )
            .optional().db()?;
        Ok(preset)
    }
}

fn parse_string_vec_json(raw: &str, col_name: &str) -> Vec<String> {
    match serde_json::from_str(raw) {
        Ok(items) => items,
        Err(err) => {
            tracing::warn!(
                code = "STO-021",
                column = col_name,
                error = %err,
                "Failed to parse JSON array column in scenario_presets; using empty list"
            );
            Vec::new()
        }
    }
}

fn parse_skill_category(raw: &str) -> kernel::SkillCategory {
    match raw {
        "research" => kernel::SkillCategory::Research,
        "development" => kernel::SkillCategory::Development,
        "operations" => kernel::SkillCategory::Operations,
        "analysis" => kernel::SkillCategory::Analysis,
        "custom" => kernel::SkillCategory::Custom,
        _ => kernel::SkillCategory::General,
    }
}

fn row_to_preset(row: &Row<'_>) -> rusqlite::Result<Skill> {
    let tools_json: String = row.get(5)?;
    let cat_raw: String = row.get(7)?;
    let tags_json: String = row.get(8)?;
    let allowed_json: String = row.get(11)?;
    let checklist_json: String = row.get(12)?;
    let usage_i64: i64 = row.get(13)?;
    Ok(Skill {
        id: row.get(0)?,
        title: row.get(1)?,
        subtitle: row.get(2)?,
        icon: row.get(3)?,
        system_prompt: row.get(4)?,
        enabled_tools: parse_string_vec_json(&tools_json, "enabled_tools_json"),
        default_model: row.get(6)?,
        category: parse_skill_category(&cat_raw),
        tags: parse_string_vec_json(&tags_json, "tags_json"),
        version: row.get(9)?,
        recommended_role: row.get(10)?,
        allowed_tools: parse_string_vec_json(&allowed_json, "allowed_tools_json"),
        checklist: parse_string_vec_json(&checklist_json, "checklist_json"),
        usage_count: u32::try_from(usage_i64.max(0)).unwrap_or(0),
        updated_at: row.get(14)?,
    })
}

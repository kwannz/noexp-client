use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Row};

use crate::json_column::{decode_or, decode_strict};
use crate::secrets::{KeyringSecretStore, MemorySecretStore, SecretBackend, SecretBackendMode};
use crate::DbResultExt;
use kernel::{AppError, AppResult, GlobalConfig, Skill};

#[derive(Clone)]
pub struct SqliteStore {
    conn: Arc<Mutex<Connection>>,
    read_conn: Option<Arc<Mutex<Connection>>>,
    secrets: Arc<dyn SecretBackend>,
}

/// UX-KEY-1: the longest value accepted as an API key. NOEXP keys are `sk-` plus 64 hex digits
/// (67 characters); 256 leaves room for other bearer-token formats while refusing pasted text.
const MAX_API_KEY_CHARS: usize = 256;

/// Refuses a value that cannot be an API key, so it is never stored or sent as a bearer token.
/// Leading and trailing whitespace is trimmed before this check, as on every use of the key; the
/// value is never cut down or searched for a key-like part.
fn require_key_shape(key: &str) -> AppResult<()> {
    if key.chars().any(char::is_whitespace) {
        return Err(AppError::coded("CFG-002", kernel::ErrorClass::UserFixable,
            "The API key contains spaces or line breaks, so it cannot be a key; nothing was saved. Paste only the key itself."));
    }
    let length = key.chars().count();
    if length > MAX_API_KEY_CHARS {
        return Err(AppError::coded("CFG-003", kernel::ErrorClass::UserFixable, format!(
            "The API key is {length} characters, longer than the {MAX_API_KEY_CHARS} a key can be; nothing was saved. Paste only the key itself."
        )));
    }
    Ok(())
}

/// Reads a saved command rule list strictly inside a row mapper.
fn decode_rules(raw: &str, index: usize, column: &str) -> rusqlite::Result<Vec<String>> {
    decode_strict(raw, column).map_err(|err| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            err.to_string().into(),
        )
    })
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

        let config_exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM global_config WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .db()?;
        if config_exists == 0 {
            let defaults = GlobalConfig::default();
            conn.execute(
                "INSERT INTO global_config (
                    id, gateway_base_url, api_key, global_user_rules,
                    default_model, max_self_heal_retries,auxiliary_model,commit_model
                ) VALUES (1, ?1, '', ?2, ?3, ?4,?3,?3)",
                params![
                    defaults.gateway_base_url,
                    defaults.global_user_rules,
                    defaults.default_model,
                    defaults.max_self_heal_retries,
                ],
            )
            .db()?;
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
            .query_map([], |row| {
                Ok((row.get::<_, u32>(0)?, row.get::<_, String>(1)?))
            })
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
    pub fn last_secret_op(&self) -> crate::SecretLastOp {
        self.secrets.last_op()
    }

    /// This build's NOEXP account sign-in, from the single secret entry (ACCT-SIGNIN-01).
    pub fn gateway_sign_in(&self) -> AppResult<Option<crate::GatewaySignIn>> {
        self.secrets.get_sign_in()
    }

    /// Saves this build's sign-in; an error means it was saved nowhere.
    pub fn save_gateway_sign_in(&self, sign_in: &crate::GatewaySignIn) -> AppResult<()> {
        self.secrets.set_sign_in(sign_in)
    }

    /// This installation's persistent, per-gateway random identity in the secret entry.
    pub fn ensure_gateway_device_id(&self) -> AppResult<String> {
        self.secrets.ensure_device_id()
    }

    /// Replaces this slot's current key only after a successful device bootstrap.
    pub fn save_gateway_app_key(&self, key: &kernel::Secret) -> AppResult<()> {
        require_key_shape(key.expose())?;
        self.secrets.set_app_key(key)?;
        // Like a newly supplied manual key, a successful App Key replaces any key retained
        // solely for migration. No plaintext credential is stored in the configuration row.
        self.lock_conn()?
            .execute(
                "UPDATE global_config SET gateway_key_needs_replacement=0 WHERE id=1",
                [],
            )
            .db()?;
        Ok(())
    }

    pub fn gateway_key_source(&self) -> AppResult<Option<String>> {
        self.secrets.key_source()
    }

    /// Clears the sign-in and, if chosen, only a key issued to the app. Identity remains stable.
    pub fn clear_gateway_account(&self, clear_app_key: bool) -> AppResult<()> {
        self.secrets.clear_account(clear_app_key)
    }

    fn load_config_row(&self, stored_key: String) -> AppResult<GlobalConfig> {
        let secret = kernel::Secret::new(stored_key.clone());
        let has_api_key = !secret.is_empty();
        let api_key_hint = secret.masked_hint();
        let keychain_degraded = self.secrets.is_degraded();

        let conn = self.lock_read_conn()?;
        conn.query_row(
            "SELECT NULL, global_user_rules,
                    default_model, max_self_heal_retries,
                    default_permission_mode, command_allow_prefixes_json,
                    command_deny_prefixes_json, strict_grounding,
                    auxiliary_model, commit_model, default_reasoning_effort, commit_style,
                    gateway_transport,gateway_migration_notice,gateway_key_needs_replacement,
                    compaction_settings_json
             FROM global_config WHERE id = 1",
            [],
            |row| {
                let perm_raw: String = row.get(4)?;
                let allow_raw: String = row.get(5)?;
                let deny_raw: String = row.get(6)?;
                let strict_i: i64 = row.get(7)?;
                let auxiliary_model: Option<String> = row
                    .get::<_, Option<String>>(8)?
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let commit_model: Option<String> = row
                    .get::<_, Option<String>>(9)?
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let commit_style_raw: String = row.get(11)?;
                let commit_style = {
                    let trimmed = commit_style_raw.trim();
                    if trimmed.is_empty() {
                        "repo_conventions".to_string()
                    } else {
                        trimmed.to_string()
                    }
                };
                let needs_key: bool = row.get(14)?;
                let compaction_raw: String = row.get(15)?;
                let compaction: kernel::CompactionSettings = serde_json::from_str(&compaction_raw)
                    .map_err(|err| {
                        rusqlite::Error::FromSqlConversionFailure(
                            15,
                            rusqlite::types::Type::Text,
                            format!("Unreadable saved compaction settings: {err}").into(),
                        )
                    })?;
                let transport: String = row.get(12)?;
                let gateway_transport = match transport.as_str() {
                    "websocket" => kernel::GatewayTransport::Websocket,
                    "http" => kernel::GatewayTransport::Http,
                    other => {
                        return Err(rusqlite::Error::FromSqlConversionFailure(
                            12,
                            rusqlite::types::Type::Text,
                            format!("Unsupported saved gateway transport {other}").into(),
                        ))
                    }
                };
                Ok(GlobalConfig {
                    // GW-01/ADR-016: the build fixes the gateway; the stored column is never trusted.
                    gateway_base_url: kernel::DEFAULT_GATEWAY_URL.to_string(),
                    gateway_transport,
                    gateway_migration_notice: row.get(13)?,
                    api_key: if needs_key {
                        String::new()
                    } else {
                        stored_key.clone()
                    },
                    has_api_key: has_api_key && !needs_key,
                    api_key_hint: if needs_key {
                        None
                    } else {
                        api_key_hint.clone()
                    },
                    keychain_degraded,
                    global_user_rules: row.get(1)?,
                    default_model: row.get(2)?,
                    max_self_heal_retries: row.get(3)?,
                    default_permission_mode: crate::workspace::parse_permission_mode(&perm_raw),
                    // STO-044: command rules fail closed; an unreadable list is never "no rules".
                    command_allow_prefixes: decode_rules(
                        &allow_raw,
                        5,
                        "global_config.command_allow_prefixes_json",
                    )?,
                    command_deny_prefixes: decode_rules(
                        &deny_raw,
                        6,
                        "global_config.command_deny_prefixes_json",
                    )?,
                    strict_grounding: strict_i != 0,
                    auxiliary_model,
                    commit_model,
                    default_reasoning_effort: crate::conversations::read_reasoning_effort(row, 10)?,
                    commit_style,
                    compaction,
                    gateway_gray: kernel::GATEWAY_IS_GRAY,
                })
            },
        )
        .db()
    }

    pub fn save_config(&self, config: &GlobalConfig) -> AppResult<GlobalConfig> {
        let normalized_url = config.gateway_base_url.trim().trim_end_matches('/');
        if normalized_url != kernel::DEFAULT_GATEWAY_URL {
            return Err(AppError::InvalidInput(
                "Only the NOEXP model gateway is supported".into(),
            ));
        }
        require_key_shape(config.api_key.trim())?;
        for model in [
            Some(config.default_model.as_str()),
            config.auxiliary_model.as_deref(),
            config.commit_model.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            self.require_offered_model(model)?;
        }
        config.compaction.validate()?;

        // S-04: Never persist plaintext API keys in SQLite.
        // - Non-empty `api_key`: store/replace in secret backend.
        // - Empty `api_key` + `has_api_key == false`: explicitly clear stored secret.
        // - Empty `api_key` + `has_api_key == true`: preserve existing secret when editing other settings.
        let pending_key: bool = self
            .lock_read_conn()?
            .query_row(
                "SELECT gateway_key_needs_replacement FROM global_config WHERE id=1",
                [],
                |row| row.get(0),
            )
            .db()?;
        let trimmed_key = config.api_key.trim();
        if !trimmed_key.is_empty() {
            self.secrets.set_api_key(trimmed_key)?;
        } else if !config.has_api_key && !pending_key {
            self.secrets.delete_api_key()?;
        }

        let allow_json = serde_json::to_string(&config.command_allow_prefixes)?;
        let deny_json = serde_json::to_string(&config.command_deny_prefixes)?;
        let perm_str = config.default_permission_mode.as_str();
        let strict_i = if config.strict_grounding { 1 } else { 0 };
        let gateway_transport = match config.gateway_transport {
            kernel::GatewayTransport::Websocket => "websocket",
            kernel::GatewayTransport::Http => "http",
        };
        let effort_str = config.default_reasoning_effort.as_str();
        let compaction_json = serde_json::to_string(&config.compaction)?;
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
                 default_model = ?3,
                 max_self_heal_retries = ?4,
                 default_permission_mode = ?5,
                 command_allow_prefixes_json = ?6,
                 command_deny_prefixes_json = ?7,
                 strict_grounding = ?8,
                 auxiliary_model = ?9,
                 commit_model = ?10,
                 default_reasoning_effort = ?11,
                 commit_style = ?12, gateway_transport = ?13,
                 gateway_migration_notice = ?14 OR (gateway_key_needs_replacement AND NOT ?15),
                 gateway_key_needs_replacement = gateway_key_needs_replacement AND NOT ?15,
                 compaction_settings_json = ?16
             WHERE id = 1",
            params![
                normalized_url,
                config.global_user_rules,
                config.default_model.trim(),
                config.max_self_heal_retries,
                perm_str,
                allow_json,
                deny_json,
                strict_i,
                kernel::DEFAULT_MODEL_ID,
                kernel::DEFAULT_MODEL_ID,
                effort_str,
                commit_style,
                gateway_transport,
                config.gateway_migration_notice,
                !trimmed_key.is_empty(),
                compaction_json,
            ],
        )
        .db()?;
        drop(conn);
        self.get_config()
    }

    pub fn list_skills(&self) -> AppResult<Vec<Skill>> {
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(&format!("{SKILL_SELECT} ORDER BY sort_order ASC, id ASC"))
            .db()?;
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
                &format!("{SKILL_SELECT} WHERE id = ?1"),
                params![preset_id],
                row_to_preset,
            )
            .optional()
            .db()?;
        Ok(preset)
    }
}

/// The one column list read by `row_to_preset`; both skill reads share it.
const SKILL_SELECT: &str = "SELECT id, title, subtitle, icon, system_prompt, enabled_tools_json, \
     default_model, category, tags_json, version, recommended_role, allowed_tools_json, \
     checklist_json, usage_count, updated_at FROM scenario_presets";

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
        enabled_tools: decode_or(&tools_json, "scenario_presets.enabled_tools_json", Vec::new),
        default_model: row.get(6)?,
        category: parse_skill_category(&cat_raw),
        tags: decode_or(&tags_json, "scenario_presets.tags_json", Vec::new),
        version: row.get(9)?,
        recommended_role: row.get(10)?,
        allowed_tools: decode_or(
            &allowed_json,
            "scenario_presets.allowed_tools_json",
            Vec::new,
        ),
        checklist: decode_or(&checklist_json, "scenario_presets.checklist_json", Vec::new),
        usage_count: u32::try_from(usage_i64.max(0)).unwrap_or(0),
        updated_at: row.get(14)?,
    })
}

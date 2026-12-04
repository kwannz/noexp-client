//! 职责：封装基于 SQLite（WAL 读写分离连接）、`SecretBackend` 与动态模型目录校验（`GW-MODELS`）的核心持久化存储 `SqliteStore` 及全局配置读写。
//! 边界与依赖：依赖 `rusqlite`、`kernel`、`crate::migrations` 与 `crate::secrets`，向上通过 `kernel::Store` 暴露给 `core`/`app`。
//! 核心不变量/约束：打开文件库时校验 `SchemaFingerprint` 并在漂移时先无损归档 `.bak.<ts>`；绝不在 SQLite 中持久化明文密钥。

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::{params, Connection, OpenFlags};

use crate::migrations::LegacyArchiveNotice;
use crate::repo::{decode_or, now_iso, opt_trimmed};
use crate::secrets::{KeyringSecretStore, SecretBackendMode};
use crate::DbResultExt;
use kernel::{AppError, AppResult, ErrorClass, GlobalConfig};

const MAX_API_KEY_CHARS: usize = 256;
const NOT_SYNCED: &str = "MDL-001";
const NOT_OFFERED: &str = "MDL-002";

#[derive(Clone)]
pub struct SqliteStore {
    conn: Arc<Mutex<Connection>>,
    read_conn: Option<Arc<Mutex<Connection>>>,
    secrets: Arc<KeyringSecretStore>,
    legacy_archive_notice: Option<Arc<LegacyArchiveNotice>>,
}

fn require_key_shape(key: &str) -> AppResult<()> {
    if key.chars().any(char::is_whitespace) {
        return Err(AppError::coded(
            "CFG-002",
            ErrorClass::UserFixable,
            "The API key contains spaces or line breaks, so it cannot be a key; nothing was saved. Paste only the key itself.",
        ));
    }
    let length = key.chars().count();
    if length > MAX_API_KEY_CHARS {
        return Err(AppError::coded(
            "CFG-003",
            ErrorClass::UserFixable,
            format!("The API key is {length} characters, longer than the {MAX_API_KEY_CHARS} a key can be; nothing was saved. Paste only the key itself."),
        ));
    }
    Ok(())
}

pub(crate) fn require_offered(conn: &Connection, model_id: &str) -> AppResult<()> {
    let id = model_id.trim();
    let synced: i64 = conn
        .query_row("SELECT COUNT(*) FROM model_directory", [], |r| r.get(0))
        .db()?;
    if synced == 0 {
        if id == kernel::DEFAULT_MODEL_ID {
            return Ok(());
        }
        return Err(AppError::coded(
            NOT_SYNCED,
            ErrorClass::UserFixable,
            format!("Model {id} cannot be checked because the NOEXP model list has not been synced yet. Test the connection or sync models in Settings → Gateway, then try again; nothing was saved."),
        ));
    }
    let offered: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM model_directory WHERE model_id = ?1",
            [id],
            |r| r.get(0),
        )
        .db()?;
    if offered == 1 {
        return Ok(());
    }
    Err(AppError::coded(
        NOT_OFFERED,
        ErrorClass::UserFixable,
        format!("Model {id} is not a chat model in the last synced NOEXP model list. Choose a listed model or sync models in Settings → Gateway; nothing was saved."),
    ))
}

fn ensure_parent_dir(path: &Path) -> AppResult<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    Ok(())
}

impl SqliteStore {
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let p = path.as_ref();
        ensure_parent_dir(p)?;
        Self::open_with_secret_backend(p, Arc::new(KeyringSecretStore::for_db_path(p)?))
    }

    pub fn open_with_secret_mode(
        path: impl AsRef<Path>,
        mode: SecretBackendMode,
    ) -> AppResult<Self> {
        let p = path.as_ref();
        ensure_parent_dir(p)?;
        Self::open_with_secret_backend(
            p,
            Arc::new(KeyringSecretStore::for_db_path_with_mode(p, mode)?),
        )
    }

    pub fn open_with_secret_backend(
        path: impl AsRef<Path>,
        secrets: Arc<KeyringSecretStore>,
    ) -> AppResult<Self> {
        let p = path.as_ref();
        ensure_parent_dir(p)?;
        let (conn, notice) = crate::migrations::open_or_archive_canonical(p)?;
        let mut store = Self {
            conn: Arc::new(Mutex::new(conn)),
            read_conn: None,
            secrets,
            legacy_archive_notice: notice.map(Arc::new),
        };
        store.configure_pragmas(false)?;
        store.init_schema()?;
        let read_conn = Connection::open_with_flags(
            p,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .db()?;
        read_conn.execute_batch(
            "PRAGMA query_only = ON; PRAGMA busy_timeout = 5000; PRAGMA cache_size = -16000; PRAGMA temp_store = MEMORY;",
        ).db()?;
        store.read_conn = Some(Arc::new(Mutex::new(read_conn)));
        Ok(store)
    }

    pub fn open_in_memory() -> AppResult<Self> {
        let store = Self {
            conn: Arc::new(Mutex::new(Connection::open_in_memory().db()?)),
            read_conn: None,
            secrets: Arc::new(KeyringSecretStore::in_memory()),
            legacy_archive_notice: None,
        };
        store.configure_pragmas(true)?;
        store.init_schema()?;
        Ok(store)
    }

    // integration-test-hook: crates/store/tests/ verifies legacy schema archival receipts and Phase 3 conversation export hook.
    pub fn legacy_archive_notice(&self) -> Option<&LegacyArchiveNotice> {
        self.legacy_archive_notice.as_deref()
    }

    pub(super) fn lock_conn(&self) -> AppResult<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|e| AppError::Storage(format!("Database mutex poisoned: {e}")))
    }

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
            conn.execute_batch(
                "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA cache_size = -16000; PRAGMA temp_store = MEMORY;",
            )
            .db()?;
        }
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
            .db()
    }

    pub fn init_schema(&self) -> AppResult<()> {
        let mut conn = self.lock_conn()?;
        crate::migrations::ensure_canonical_in_place(&mut conn)?;
        let exists: i64 = conn
            .query_row("SELECT COUNT(*) FROM global_config WHERE id = 1", [], |r| {
                r.get(0)
            })
            .db()?;
        if exists == 0 {
            let d = GlobalConfig::default();
            conn.execute(
                "INSERT INTO global_config (id, gateway_base_url, api_key, global_user_rules, default_model, max_self_heal_retries, auxiliary_model, commit_model)
                 VALUES (1, ?1, '', ?2, ?3, ?4, ?3, ?3)",
                params![d.gateway_base_url, d.global_user_rules, d.default_model, d.max_self_heal_retries],
            )
            .db()?;
        }
        Ok(())
    }

    pub fn record_model_directory(&self, model_ids: &[String]) -> AppResult<()> {
        self.in_tx(|tx| {
            tx.execute("DELETE FROM model_directory", []).db()?;
            let now = now_iso();
            for id in model_ids {
                tx.execute(
                    "INSERT OR IGNORE INTO model_directory (model_id, synced_at) VALUES (?1, ?2)",
                    params![id, now],
                )
                .db()?;
            }
            Ok(())
        })
    }

    pub fn require_offered_model(&self, model_id: &str) -> AppResult<()> {
        require_offered(&*self.lock_read_conn()?, model_id)
    }

    pub fn get_config(&self) -> AppResult<GlobalConfig> {
        self.load_config_row(match self.secrets.get_api_key()? {
            Some(k) => k,
            None => String::new(),
        })
    }

    pub fn get_config_without_secret(&self) -> AppResult<GlobalConfig> {
        self.load_config_row(match self.secrets.get_cached_api_key() {
            Some(k) => k,
            None => String::new(),
        })
    }

    pub fn last_secret_op(&self) -> crate::SecretLastOp {
        self.secrets.last_op()
    }
    pub fn gateway_sign_in(&self) -> AppResult<Option<crate::GatewaySignIn>> {
        self.secrets.get_sign_in()
    }
    pub fn save_gateway_sign_in(&self, sign_in: &crate::GatewaySignIn) -> AppResult<()> {
        self.secrets.set_sign_in(sign_in)
    }
    pub fn ensure_gateway_device_id(&self) -> AppResult<String> {
        self.secrets.ensure_device_id()
    }
    pub fn save_gateway_app_key(&self, key: &kernel::Secret) -> AppResult<()> {
        require_key_shape(key.expose())?;
        self.secrets.set_app_key(key)?;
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
    pub fn clear_gateway_account(&self, clear_app_key: bool) -> AppResult<()> {
        self.secrets.clear_account(clear_app_key)
    }

    fn load_config_row(&self, stored_key: String) -> AppResult<GlobalConfig> {
        let secret = kernel::Secret::new(stored_key.clone());
        let (has_api_key, api_key_hint, keychain_degraded) = (
            !secret.is_empty(),
            secret.masked_hint(),
            self.secrets.is_degraded(),
        );
        self.lock_read_conn()?
            .query_row(
                "SELECT NULL, global_user_rules, default_model, max_self_heal_retries, default_permission_mode,
                        command_allow_prefixes_json, command_deny_prefixes_json, strict_grounding,
                        auxiliary_model, commit_model, default_reasoning_effort, commit_style,
                        gateway_transport, gateway_migration_notice, gateway_key_needs_replacement,
                        compaction_settings_json
                 FROM global_config WHERE id = 1",
                [],
                |row| {
                    let needs_key: bool = row.get(14)?;
                    let compaction: kernel::CompactionSettings =
                        serde_json::from_str(&row.get::<_, String>(15)?).map_err(|err| {
                            rusqlite::Error::FromSqlConversionFailure(
                                15,
                                rusqlite::types::Type::Text,
                                format!("Unreadable saved compaction settings: {err}").into(),
                            )
                        })?;
                    let gateway_transport = match row.get::<_, String>(12)?.as_str() {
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
                    let cs_raw: String = row.get(11)?;
                    Ok(GlobalConfig {
                        gateway_base_url: kernel::DEFAULT_GATEWAY_URL.to_string(),
                        gateway_transport,
                        gateway_migration_notice: row.get(13)?,
                        api_key: if needs_key { String::new() } else { stored_key.clone() },
                        has_api_key: has_api_key && !needs_key,
                        api_key_hint: if needs_key { None } else { api_key_hint.clone() },
                        keychain_degraded,
                        global_user_rules: row.get(1)?,
                        default_model: row.get(2)?,
                        max_self_heal_retries: row.get(3)?,
                        default_permission_mode: crate::workspace::parse_permission_mode(&row.get::<_, String>(4)?),
                        command_allow_prefixes: decode_or(&row.get::<_, String>(5)?, "global_config.command_allow_prefixes_json", Vec::new),
                        command_deny_prefixes: decode_or(&row.get::<_, String>(6)?, "global_config.command_deny_prefixes_json", Vec::new),
                        strict_grounding: row.get::<_, i64>(7)? != 0,
                        auxiliary_model: opt_trimmed(row.get::<_, Option<String>>(8)?.as_deref()).map(str::to_owned),
                        commit_model: opt_trimmed(row.get::<_, Option<String>>(9)?.as_deref()).map(str::to_owned),
                        default_reasoning_effort: crate::conversations::read_reasoning_effort(row, 10)?,
                        commit_style: opt_trimmed(Some(&cs_raw)).unwrap_or("repo_conventions").to_string(),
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
        let trimmed_key = config.api_key.trim();
        require_key_shape(trimmed_key)?;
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

        let pending_key: bool = self
            .lock_read_conn()?
            .query_row(
                "SELECT gateway_key_needs_replacement FROM global_config WHERE id=1",
                [],
                |r| r.get(0),
            )
            .db()?;
        if !trimmed_key.is_empty() {
            self.secrets.set_api_key(trimmed_key)?;
        } else if !config.has_api_key && !pending_key {
            self.secrets.delete_api_key()?;
        }

        let transport = match config.gateway_transport {
            kernel::GatewayTransport::Websocket => "websocket",
            kernel::GatewayTransport::Http => "http",
        };
        let commit_style = opt_trimmed(Some(&config.commit_style)).unwrap_or("repo_conventions");
        self.with_conn(|c| {
            c.execute(
                "UPDATE global_config SET gateway_base_url = ?1, api_key = '', global_user_rules = ?2,
                        default_model = ?3, max_self_heal_retries = ?4, default_permission_mode = ?5,
                        command_allow_prefixes_json = ?6, command_deny_prefixes_json = ?7, strict_grounding = ?8,
                        auxiliary_model = ?9, commit_model = ?10, default_reasoning_effort = ?11,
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
                    config.default_permission_mode.as_str(),
                    serde_json::to_string(&config.command_allow_prefixes)?,
                    serde_json::to_string(&config.command_deny_prefixes)?,
                    i64::from(config.strict_grounding),
                    kernel::DEFAULT_MODEL_ID,
                    kernel::DEFAULT_MODEL_ID,
                    config.default_reasoning_effort.as_str(),
                    commit_style,
                    transport,
                    config.gateway_migration_notice,
                    !trimmed_key.is_empty(),
                    serde_json::to_string(&config.compaction)?,
                ],
            )
            .db()
            .map(|_| ())
        })?;
        self.get_config()
    }
}

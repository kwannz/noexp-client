//! 职责：封装基于 SQLite（WAL 只读连接池 + 写连接）、`SecretBackend` 与模型目录缓存（`GW-MODELS`）的核心存储 `SqliteStore` 及全局配置读写。
//! 边界与依赖：依赖 `rusqlite`、`kernel`、`crate::migrations` 与 `crate::secrets`，向上通过 `kernel::Store` 暴露给 `core`/`app`。
//! 核心不变量/约束：打开文件库时校验 `SchemaFingerprint` 并在漂移时先无损归档 `.bak.<ts>`；只读池恒设 `query_only = ON`；绝不在 SQLite 中存明文密钥。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use rusqlite::{params, params_from_iter, types::Value as SqlVal, Connection, OpenFlags};

use crate::migrations::LegacyArchiveNotice;
use crate::repo::{decode_or, decode_strict, now_iso, opt_trimmed, query_vec, RowExt};
use crate::secrets::{SecretBackendMode, SecretStore};
use crate::DbResultExt;
use kernel::{
    AppError, AppResult, ErrorClass, FanoutSessionView, GlobalConfig, InterruptedRunInfo,
    ModelProviderConfig, ModelSpec, ProviderApiKind, QueuedMessage,
};

const MAX_API_KEY_CHARS: usize = 256;
const NOT_SYNCED: &str = "MDL-001";
const NOT_OFFERED: &str = "MDL-002";
const READ_POOL_MAX: usize = 4;
const READ_PRAGMAS: &str = "PRAGMA query_only = ON; PRAGMA busy_timeout = 5000; PRAGMA cache_size = -16000; PRAGMA mmap_size = 268435456; PRAGMA temp_store = MEMORY;";

#[derive(Debug, Clone)]
pub struct StartupRecoveryReport {
    pub interrupted_runs: Vec<InterruptedRunInfo>,
    pub in_progress_run_count: usize,
    pub interrupted_fanouts: Vec<FanoutSessionView>,
    pub orphaned_queued_messages: Vec<QueuedMessage>,
}

pub(crate) struct ReadConnPool {
    db_path: PathBuf,
    pragmas: &'static str,
    max_size: usize,
    idle: Mutex<Vec<Connection>>,
    created: AtomicUsize,
    cond: Condvar,
}

pub(crate) struct PooledReadConn<'a> {
    pool: &'a ReadConnPool,
    conn: Option<Connection>,
}

impl Drop for PooledReadConn<'_> {
    fn drop(&mut self) {
        if let (Some(conn), Ok(mut idle)) = (self.conn.take(), self.pool.idle.lock()) {
            idle.push(conn);
            self.pool.cond.notify_one();
        }
    }
}

impl PooledReadConn<'_> {
    pub(crate) fn conn(&self) -> &Connection {
        self.conn.as_ref().expect("pooled connection present")
    }
}

impl ReadConnPool {
    fn open(path: &Path, max_size: usize) -> AppResult<Self> {
        Self::open_with_pragmas(path, max_size, READ_PRAGMAS)
    }

    pub(crate) fn open_with_pragmas(
        path: &Path,
        max_size: usize,
        pragmas: &'static str,
    ) -> AppResult<Self> {
        let warm = Self::open_one(path, pragmas)?;
        Ok(Self {
            db_path: path.to_path_buf(),
            pragmas,
            max_size: max_size.max(1),
            idle: Mutex::new(vec![warm]),
            created: AtomicUsize::new(1),
            cond: Condvar::new(),
        })
    }

    fn open_one(path: &Path, pragmas: &str) -> AppResult<Connection> {
        let c = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .db()?;
        c.execute_batch(pragmas).db()?;
        Ok(c)
    }

    pub(crate) fn acquire(&self) -> AppResult<PooledReadConn<'_>> {
        let mut idle = self
            .idle
            .lock()
            .map_err(|e| AppError::Storage(format!("Database read pool mutex poisoned: {e}")))?;
        loop {
            if let Some(conn) = idle.pop() {
                return Ok(PooledReadConn {
                    pool: self,
                    conn: Some(conn),
                });
            }
            let cur = self.created.load(Ordering::Acquire);
            if cur < self.max_size
                && self
                    .created
                    .compare_exchange(cur, cur + 1, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
            {
                drop(idle);
                return match Self::open_one(&self.db_path, self.pragmas) {
                    Ok(conn) => Ok(PooledReadConn {
                        pool: self,
                        conn: Some(conn),
                    }),
                    Err(err) => {
                        self.created.fetch_sub(1, Ordering::AcqRel);
                        self.cond.notify_one();
                        Err(err)
                    }
                };
            }
            idle = self
                .cond
                .wait(idle)
                .map_err(|e| AppError::Storage(format!("Database read pool wait poisoned: {e}")))?;
        }
    }
}

#[derive(Clone)]
pub struct SqliteStore {
    conn: Arc<Mutex<Connection>>,
    read_pool: Option<Arc<ReadConnPool>>,
    secrets: Arc<SecretStore>,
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
    let provider_synced: i64 = conn
        .query_row("SELECT COUNT(*) FROM provider_catalog_cache", [], |r| {
            r.get(0)
        })
        .db()?;
    if synced == 0 && provider_synced == 0 {
        if id == kernel::DEFAULT_MODEL_ID {
            return Ok(());
        }
        return Err(AppError::coded(
            NOT_SYNCED,
            ErrorClass::UserFixable,
            format!("Model {id} cannot be checked because the model lists have not been synced yet. Test the connection or sync models in Settings → Gateway, then try again; nothing was saved."),
        ));
    }
    let offered: i64 = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM model_directory WHERE model_id = ?1)
                  + (SELECT COUNT(*) FROM provider_catalog_cache WHERE model_id = ?1)",
            [id],
            |r| r.get(0),
        )
        .db()?;
    if offered > 0 {
        return Ok(());
    }
    Err(AppError::coded(
        NOT_OFFERED,
        ErrorClass::UserFixable,
        format!("Model {id} is not a chat model in the last synced model list. Choose a listed model or sync models in Settings → Gateway; nothing was saved."),
    ))
}

fn ensure_parent_dir(path: &Path) -> AppResult<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    Ok(())
}

fn parse_provider_api_kind(raw: &str) -> AppResult<ProviderApiKind> {
    match raw {
        "openai_completions" => Ok(ProviderApiKind::OpenAiCompletions),
        "openai_responses" => Ok(ProviderApiKind::OpenAiResponses),
        other => Err(AppError::Storage(format!(
            "Unsupported saved provider api_kind '{other}'"
        ))),
    }
}

fn provider_api_kind_str(kind: ProviderApiKind) -> &'static str {
    match kind {
        ProviderApiKind::OpenAiCompletions => "openai_completions",
        ProviderApiKind::OpenAiResponses => "openai_responses",
    }
}

fn read_model_providers(conn: &Connection) -> AppResult<Vec<ModelProviderConfig>> {
    let rows = query_vec(
        conn,
        "SELECT id, name, base_url, api_kind, enabled, has_api_key FROM model_providers ORDER BY id ASC",
        [],
        |r| {
            Ok((
                r.col::<String>(0)?,
                r.col::<String>(1)?,
                r.col::<String>(2)?,
                r.col::<String>(3)?,
                r.col::<bool>(4)?,
                r.col::<bool>(5)?,
            ))
        },
    )?;
    rows.into_iter()
        .map(|(id, name, base_url, api_kind, enabled, has_api_key)| {
            Ok(ModelProviderConfig {
                id,
                name,
                base_url,
                api_kind: parse_provider_api_kind(&api_kind)?,
                enabled,
                api_key: String::new(),
                has_api_key,
            })
        })
        .collect()
}

fn replace_model_providers(conn: &Connection, providers: &[ModelProviderConfig]) -> AppResult<()> {
    if providers.is_empty() {
        conn.execute("DELETE FROM model_providers", []).db()?;
        return Ok(());
    }
    let ids: Vec<&str> = providers
        .iter()
        .map(|provider| provider.id.as_str())
        .collect();
    let placeholders = vec!["?"; ids.len()].join(",");
    conn.execute(
        &format!("DELETE FROM model_providers WHERE id NOT IN ({placeholders})"),
        params_from_iter(ids.iter().map(|id| SqlVal::Text((*id).to_owned()))),
    )
    .db()?;
    let now = now_iso();
    for provider in providers {
        conn.execute(
            "INSERT INTO model_providers (id, name, base_url, api_kind, enabled, has_api_key, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, base_url = excluded.base_url,
                 api_kind = excluded.api_kind, enabled = excluded.enabled,
                 has_api_key = excluded.has_api_key, updated_at = excluded.updated_at",
            params![
                provider.id,
                provider.name,
                provider.base_url,
                provider_api_kind_str(provider.api_kind),
                i64::from(provider.enabled),
                i64::from(provider.has_api_key),
                now
            ],
        )
        .db()?;
    }
    Ok(())
}

fn read_provider_catalog_cache(conn: &Connection, provider_id: &str) -> AppResult<Vec<ModelSpec>> {
    query_vec(
        conn,
        "SELECT spec_json FROM provider_catalog_cache WHERE provider_id = ?1 ORDER BY model_id ASC",
        [provider_id],
        |r| decode_strict(&r.col::<String>(0)?, "provider_catalog_cache.spec_json"),
    )
}

fn replace_provider_catalog_cache(
    conn: &Connection,
    provider_id: &str,
    models: &[ModelSpec],
) -> AppResult<()> {
    conn.execute(
        "DELETE FROM provider_catalog_cache WHERE provider_id = ?1",
        [provider_id],
    )
    .db()?;
    let now = now_iso();
    for spec in models {
        let model_id = spec.id.trim();
        if model_id.is_empty() {
            continue;
        }
        conn.execute(
            "INSERT OR REPLACE INTO provider_catalog_cache (provider_id, model_id, spec_json, synced_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![provider_id, model_id, serde_json::to_string(spec)?, now],
        )
        .db()?;
    }
    Ok(())
}

impl SqliteStore {
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let p = path.as_ref();
        let secrets = Arc::new(SecretStore::for_db_path(p)?);
        Self::open_with_secret_backend(p, secrets)
    }

    pub fn open_with_secret_mode(
        path: impl AsRef<Path>,
        mode: SecretBackendMode,
    ) -> AppResult<Self> {
        let p = path.as_ref();
        ensure_parent_dir(p)?;
        Self::open_with_secret_backend(p, Arc::new(SecretStore::for_db_path_with_mode(p, mode)?))
    }

    pub fn open_with_secret_backend(
        path: impl AsRef<Path>,
        secrets: Arc<SecretStore>,
    ) -> AppResult<Self> {
        let p = path.as_ref();
        ensure_parent_dir(p)?;
        let (conn, notice) = crate::migrations::open_or_archive_canonical(p)?;
        let mut store = Self {
            conn: Arc::new(Mutex::new(conn)),
            read_pool: None,
            secrets,
            legacy_archive_notice: notice.map(Arc::new),
        };
        store.configure_pragmas(false)?;
        store.init_schema()?;
        store.read_pool = Some(Arc::new(ReadConnPool::open(p, READ_POOL_MAX)?));
        Ok(store)
    }

    pub fn open_in_memory() -> AppResult<Self> {
        let store = Self {
            conn: Arc::new(Mutex::new(Connection::open_in_memory().db()?)),
            read_pool: None,
            secrets: Arc::new(SecretStore::in_memory()),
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

    pub(super) fn run_read<T>(&self, f: impl FnOnce(&Connection) -> AppResult<T>) -> AppResult<T> {
        match self.read_pool.as_ref() {
            Some(pool) => f(pool.acquire()?.conn()),
            None => f(&*self.lock_conn()?),
        }
    }

    fn configure_pragmas(&self, in_memory: bool) -> AppResult<()> {
        let conn = self.lock_conn()?;
        if !in_memory {
            conn.execute_batch(
                "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA cache_size = -16000; PRAGMA mmap_size = 268435456; PRAGMA temp_store = MEMORY;",
            )
            .db()?;
        }
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
            .db()
    }

    pub fn init_schema(&self) -> AppResult<()> {
        let needs_fts_backfill = {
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
                    "INSERT INTO global_config (id, gateway_base_url, api_key, global_user_rules, default_model, max_self_heal_retries, auxiliary_model, commit_model, default_permission_mode)
                     VALUES (1, ?1, '', ?2, ?3, ?4, ?3, ?3, ?5)",
                    params![d.gateway_base_url, d.global_user_rules, d.default_model, d.max_self_heal_retries, d.default_permission_mode.as_str()],
                )
                .db()?;
            }
            conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM conversations) AND NOT EXISTS(SELECT 1 FROM session_search_fts)",
                [],
                |r| r.get::<_, bool>(0),
            )
            .db()?
        };
        if needs_fts_backfill {
            self.session_index_projection().rebuild_all()?;
        }
        Ok(())
    }

    pub fn record_model_directory(&self, model_ids: &[String]) -> AppResult<()> {
        self.in_tx(|tx| {
            let clean: Vec<&str> = model_ids
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            if clean.is_empty() {
                tx.execute("DELETE FROM model_directory", []).db()?;
                return Ok(());
            }
            let placeholders = vec!["?"; clean.len()].join(",");
            tx.execute(
                &format!("DELETE FROM model_directory WHERE model_id NOT IN ({placeholders})"),
                params_from_iter(clean.iter().map(|s| SqlVal::Text((*s).to_owned()))),
            )
            .db()?;
            let now = now_iso();
            for id in clean {
                tx.execute(
                    "INSERT INTO model_directory (model_id, synced_at) VALUES (?1, ?2)
                     ON CONFLICT(model_id) DO UPDATE SET synced_at = excluded.synced_at",
                    params![id, now],
                )
                .db()?;
            }
            Ok(())
        })
    }

    // integration-test-hook: SWR model catalog persistence wired by Phase 5-7 integrator (crates/store/tests/integration_cases/global_search.rs)
    pub fn save_model_catalog_cache(&self, models: &[ModelSpec]) -> AppResult<()> {
        self.in_tx(|tx| {
            tx.execute("DELETE FROM model_directory", []).db()?;
            let now = now_iso();
            for spec in models {
                let id = spec.id.trim();
                if !id.is_empty() {
                    tx.execute(
                        "INSERT OR REPLACE INTO model_directory (model_id, synced_at, spec_json) VALUES (?1, ?2, ?3)",
                        params![id, now, serde_json::to_string(spec)?],
                    )
                    .db()?;
                }
            }
            Ok(())
        })
    }

    /// Clears cached `ModelSpec` payloads without deleting the last synced `model_directory` IDs.
    pub fn clear_model_catalog_cache(&self) -> AppResult<()> {
        self.in_tx(|tx| {
            tx.execute("UPDATE model_directory SET spec_json = NULL", [])
                .db()?;
            Ok(())
        })
    }

    // integration-test-hook: SWR model catalog persistence wired by Phase 5-7 integrator (crates/store/tests/integration_cases/global_search.rs)
    pub fn load_model_catalog_cache(&self) -> AppResult<Vec<ModelSpec>> {
        self.with_read(|c| {
            query_vec(
                c,
                "SELECT spec_json FROM model_directory WHERE spec_json IS NOT NULL ORDER BY rowid ASC",
                [],
                |r| decode_strict(&r.col::<String>(0)?, "model_directory.spec_json"),
            )
        })
    }

    /// Provider metadata never contains a plaintext key: keys live in `.noexp_secret` slots.
    pub fn load_model_providers(&self) -> AppResult<Vec<ModelProviderConfig>> {
        self.with_read(read_model_providers)
    }

    /// Replaces provider metadata only. Callers write/delete keys through the origin-scoped
    /// `SecretStore` methods; this table intentionally has no key column.
    #[cfg(test)]
    pub(crate) fn save_model_providers(&self, providers: &[ModelProviderConfig]) -> AppResult<()> {
        let normalized: Vec<ModelProviderConfig> = providers
            .iter()
            .map(|provider| {
                let mut clean = provider.clone();
                clean.base_url = kernel::normalize_provider_base_url(&provider.base_url)?;
                clean.api_key.clear();
                Ok(clean)
            })
            .collect::<AppResult<_>>()?;
        kernel::validate_model_providers(&normalized)?;
        self.in_tx(|tx| replace_model_providers(tx, &normalized))
    }

    pub fn load_provider_catalog_cache(&self, provider_id: &str) -> AppResult<Vec<ModelSpec>> {
        let provider_id = provider_id.trim();
        kernel::validate_provider_id(provider_id)?;
        self.with_read(|c| read_provider_catalog_cache(c, provider_id))
    }

    pub fn save_provider_catalog_cache(
        &self,
        provider_id: &str,
        models: &[ModelSpec],
    ) -> AppResult<()> {
        let provider_id = provider_id.trim();
        kernel::validate_provider_id(provider_id)?;
        self.in_tx(|tx| {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM model_providers WHERE id = ?1)",
                    [provider_id],
                    |r| r.get(0),
                )
                .db()?;
            if !exists {
                return Err(AppError::NotFound(format!(
                    "Model provider {provider_id} is not configured"
                )));
            }
            replace_provider_catalog_cache(tx, provider_id, models)
        })
    }

    /// Adopts the first provider chat model for the factory-default model slots and any empty
    /// conversations still on the factory default, without touching credentials or provider rows.
    pub fn adopt_provider_default_model(&self, model_id: &str) -> AppResult<()> {
        let model_id = model_id.trim();
        if model_id.is_empty() {
            return Err(AppError::InvalidInput(
                "Default model cannot be empty".into(),
            ));
        }
        self.in_tx(|tx| {
            tx.execute(
                "UPDATE global_config SET
                     default_model = CASE WHEN default_model = ?1 THEN ?2 ELSE default_model END,
                     auxiliary_model = CASE WHEN auxiliary_model = ?1 THEN ?2 ELSE auxiliary_model END,
                     commit_model = CASE WHEN commit_model = ?1 THEN ?2 ELSE commit_model END
                 WHERE id = 1",
                params![kernel::DEFAULT_MODEL_ID, model_id],
            )
            .db()?;
            tx.execute(
                "UPDATE conversations SET active_model = ?2 WHERE root_message_id IS NULL AND active_model = ?1",
                params![kernel::DEFAULT_MODEL_ID, model_id],
            )
            .db()
            .map(|_| ())
        })
    }

    pub fn recover_startup_state(&self) -> AppResult<StartupRecoveryReport> {
        self.in_tx(|tx| {
            Ok(StartupRecoveryReport {
                interrupted_runs: crate::run_trace::recover_interrupted_runs_tx(tx)?,
                in_progress_run_count: crate::run_trace::count_in_progress_runs_conn(tx)?,
                interrupted_fanouts: crate::workflows::recover_interrupted_fanouts_tx(tx)?,
                orphaned_queued_messages:
                    crate::message_queue::recover_orphaned_dispatched_messages_tx(tx)?,
            })
        })
    }

    pub fn require_offered_model(&self, model_id: &str) -> AppResult<()> {
        self.with_read(|c| require_offered(c, model_id))
    }

    pub fn require_offered_chat_model(&self, model_id: &str) -> AppResult<()> {
        self.require_offered_model(model_id)?;
        if kernel::ModelKind::infer(model_id) != Some(kernel::ModelKind::Chat) {
            return Err(AppError::coded(
                "MDL-003",
                kernel::ErrorClass::UserFixable,
                format!(
                    "{} is an image generation model and cannot be used for text-only tasks",
                    model_id.trim()
                ),
            ));
        }
        Ok(())
    }

    #[allow(clippy::redundant_closure)]
    pub fn get_config(&self) -> AppResult<GlobalConfig> {
        self.load_config_row(self.secrets.get_api_key()?.unwrap_or_else(|| String::new()))
    }

    #[allow(clippy::redundant_closure)]
    pub fn get_config_without_secret(&self) -> AppResult<GlobalConfig> {
        self.load_config_row(
            self.secrets
                .get_cached_api_key()
                .unwrap_or_else(|| String::new()),
        )
    }

    pub fn last_secret_op(&self) -> crate::SecretLastOp {
        self.secrets.last_op()
    }
    /// Reads an origin-scoped API key from `.noexp_secret` (NOEXP gateway or external provider).
    pub fn get_api_key_for_origin(&self, origin: &str) -> AppResult<Option<String>> {
        self.secrets.get_api_key_for_origin(origin)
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
            .db()
            .map(|_| ())
    }
    pub fn gateway_key_source(&self) -> AppResult<Option<String>> {
        self.secrets.key_source()
    }
    pub fn clear_gateway_account(&self, clear_app_key: bool) -> AppResult<()> {
        self.secrets.clear_account(clear_app_key)
    }

    fn load_config_row(&self, stored_key: String) -> AppResult<GlobalConfig> {
        let secret = kernel::Secret::new(stored_key.clone());
        let (has_api_key, api_key_hint) = (!secret.is_empty(), secret.masked_hint());
        self.with_read(|c| {
            let mut config = c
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
                        // Legacy wire field: file storage is primary, never a fallback.
                        keychain_degraded: false,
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
                        providers: Vec::new(),
                        gateway_gray: kernel::GATEWAY_IS_GRAY,
                    })
                },
            )
            .db()?;
            config.providers = read_model_providers(c)?;
            Ok(config)
        })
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
        config.compaction.validate()?;

        let mut providers = Vec::with_capacity(config.providers.len());
        for provider in &config.providers {
            let mut clean = provider.clone();
            clean.base_url = kernel::normalize_provider_base_url(&provider.base_url)?;
            providers.push(clean);
        }
        kernel::validate_model_providers(&providers)?;

        let previous_providers = self.load_model_providers()?;
        let pending_key: bool = self.with_read(|c| {
            c.query_row(
                "SELECT gateway_key_needs_replacement FROM global_config WHERE id=1",
                [],
                |r| r.get(0),
            )
            .db()
        })?;
        let noexp_unconfigured = trimmed_key.is_empty() && !config.has_api_key && !pending_key;
        let cached_provider_default: Option<String> = if noexp_unconfigured {
            self.with_read(|c| {
                let noexp_synced: i64 = c
                    .query_row("SELECT COUNT(*) FROM model_directory", [], |r| r.get(0))
                    .db()?;
                if noexp_synced > 0 {
                    return Ok(None);
                }
                let rows = query_vec(
                    c,
                    "SELECT model_id FROM provider_catalog_cache ORDER BY CASE WHEN provider_id = 'deepseek' THEN 0 ELSE 1 END, rowid ASC",
                    [],
                    |r| r.col::<String>(0),
                )?;
                Ok(rows
                    .into_iter()
                    .find(|id| kernel::ModelKind::infer(id) == Some(kernel::ModelKind::Chat)))
            })?
        } else {
            None
        };

        let raw_default = config.default_model.trim();
        let effective_default = if raw_default == kernel::DEFAULT_MODEL_ID {
            cached_provider_default
                .as_deref()
                .unwrap_or(raw_default)
                .to_string()
        } else {
            raw_default.to_string()
        };
        let resolve_side_model = |slot: Option<&str>| -> String {
            match slot.map(str::trim).filter(|s| !s.is_empty()) {
                Some(id) if id == kernel::DEFAULT_MODEL_ID && cached_provider_default.is_some() => {
                    effective_default.clone()
                }
                Some(id) => id.to_string(),
                None => effective_default.clone(),
            }
        };
        let effective_aux = resolve_side_model(config.auxiliary_model.as_deref());
        let effective_commit = resolve_side_model(config.commit_model.as_deref());
        for model in [
            effective_default.as_str(),
            effective_aux.as_str(),
            effective_commit.as_str(),
        ] {
            self.require_offered_chat_model(model)?;
        }

        if !trimmed_key.is_empty() {
            self.secrets.set_api_key(trimmed_key)?;
        } else if !config.has_api_key && !pending_key {
            self.secrets.delete_api_key()?;
        }
        let mut active_origins = std::collections::BTreeSet::new();
        for provider in &mut providers {
            if let Ok(origin) = crate::normalize_origin(&provider.base_url) {
                active_origins.insert(origin);
            }
            let key = provider.api_key.trim().to_string();
            if !key.is_empty() {
                self.secrets
                    .set_api_key_for_origin(&provider.base_url, &key)?;
            } else if !provider.has_api_key {
                self.secrets.delete_api_key_for_origin(&provider.base_url)?;
            }
            provider.has_api_key = self
                .secrets
                .get_api_key_for_origin(&provider.base_url)?
                .is_some();
            provider.api_key.clear();
        }
        let mut invalidate_cache_ids = Vec::new();
        for old in &previous_providers {
            if let Ok(old_origin) = crate::normalize_origin(&old.base_url) {
                if old_origin != kernel::GATEWAY_ORIGIN && !active_origins.contains(&old_origin) {
                    self.secrets.delete_api_key_for_origin(&old.base_url)?;
                }
            }
            if let Some(next) = providers.iter().find(|p| p.id == old.id) {
                if next.base_url != old.base_url || !next.has_api_key {
                    invalidate_cache_ids.push(old.id.clone());
                }
            }
        }

        let transport = match config.gateway_transport {
            kernel::GatewayTransport::Websocket => "websocket",
            kernel::GatewayTransport::Http => "http",
        };
        let commit_style = opt_trimmed(Some(&config.commit_style)).unwrap_or("repo_conventions");
        self.in_tx(|tx| {
            tx.execute(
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
                    effective_default,
                    config.max_self_heal_retries,
                    config.default_permission_mode.as_str(),
                    serde_json::to_string(&config.command_allow_prefixes)?,
                    serde_json::to_string(&config.command_deny_prefixes)?,
                    i64::from(config.strict_grounding),
                    effective_aux,
                    effective_commit,
                    config.default_reasoning_effort.as_str(),
                    commit_style,
                    transport,
                    config.gateway_migration_notice,
                    !trimmed_key.is_empty(),
                    serde_json::to_string(&config.compaction)?,
                ],
            )
            .db()?;
            replace_model_providers(tx, &providers)?;
            for provider_id in &invalidate_cache_ids {
                tx.execute(
                    "DELETE FROM provider_catalog_cache WHERE provider_id = ?1",
                    [provider_id],
                )
                .db()?;
            }
            Ok(())
        })?;
        self.get_config()
    }
}

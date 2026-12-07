//! 职责：`crates/app` 单一组合根（`AppContext`），装配 `store`、`net`、`drivers`、`core` 与 `pi` 运行时供桌面与 Web 壳层共用。
//! 边界与依赖：位于 `crates/app`，向上暴露给 `desktop` 与 `server`，内部不绑定具体传输协议。
//! 核心不变量/约束：启动崩溃恢复合并为单事务且保证残留运行归零；孤儿工作树清理异步后台执行，绝不阻塞冷启动或端口绑定。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use uuid::Uuid;

use core::guard::workspace_files::WorkspaceWriteLocks;
use core::{AskGate, SshManager};
use drivers::{CuaDriver, EgoLiteConfig, EgoLiteDriver, LocalWorkspaceHost, SystemSshExecutor};
use kernel::{
    AppError, AppResult, BrowserDriver, ComputerDriver, EventSink, ModelClient, RunEvent,
    SshDriver, WorkspaceHost,
};
use net::HttpModelClient;
use store::{SecretBackendMode, SqliteStore};

use crate::account::AccountService;
use crate::background_tracker::BackgroundTaskTracker;
use crate::event_log::{EventReplayBatch, EventReplayLog, EventSubscription};
use crate::memory_router::RoutedMemoryStore;
use crate::pi::{
    migrate_legacy_conversations_on_startup, AppCredentialProvider, PiRuntime, PiRuntimePaths,
};
use crate::startup_cleanup::StartupCleanupHandle;

struct SqliteCatalogPersistence {
    store: Arc<SqliteStore>,
}

impl SqliteCatalogPersistence {
    fn is_gateway_origin(origin: &str) -> bool {
        store::normalize_origin(origin)
            .map(|origin| origin == kernel::GATEWAY_ORIGIN)
            .unwrap_or(false)
    }

    fn provider_id_for_origin(&self, origin: &str) -> Option<String> {
        if Self::is_gateway_origin(origin) {
            return None;
        }
        let target = store::normalize_origin(origin).ok()?;
        self.store
            .load_model_providers()
            .ok()?
            .into_iter()
            .find_map(|provider| {
                let provider_origin = store::normalize_origin(&provider.base_url).ok()?;
                (provider_origin == target).then_some(provider.id)
            })
    }
}

impl net::sse::CatalogPersistence for SqliteCatalogPersistence {
    fn load(&self, origin: &str, _api_key_hash: &str) -> Option<Vec<kernel::ModelSpec>> {
        let loaded = match self.provider_id_for_origin(origin) {
            Some(provider_id) => self.store.load_provider_catalog_cache(&provider_id),
            None => self.store.load_model_catalog_cache(),
        };
        loaded.ok().filter(|models| !models.is_empty())
    }

    fn save(&self, origin: &str, _api_key_hash: &str, models: &[kernel::ModelSpec]) {
        let saved = match self.provider_id_for_origin(origin) {
            Some(provider_id) => self.store.save_provider_catalog_cache(&provider_id, models),
            None => self.store.save_model_catalog_cache(models),
        };
        if let Err(err) = saved {
            tracing::warn!(
                module = "CAT",
                origin = %origin,
                error = %err,
                "Failed to persist SWR model catalog cache to SQLite"
            );
        }
    }

    fn clear(&self, origin: &str, _api_key_hash: &str) {
        let cleared = match self.provider_id_for_origin(origin) {
            Some(provider_id) => self.store.save_provider_catalog_cache(&provider_id, &[]),
            None => self.store.clear_model_catalog_cache(),
        };
        if let Err(err) = cleared {
            tracing::warn!(
                module = "CAT",
                origin = %origin,
                error = %err,
                "Failed to clear SWR model catalog cache in SQLite"
            );
        }
    }
}

/// Single composition root wiring all backend crates (`store`, `net`, `drivers`, `core`)
/// for both `desktop` (Tauri) and `server` (HTTP) shells.
#[derive(Clone)]
pub struct AppContext {
    pub store: Arc<SqliteStore>,
    pub model_client: Arc<dyn ModelClient>,
    pub browser: Arc<dyn BrowserDriver>,
    pub approval_gate: Arc<AskGate>,
    pub ssh: Arc<SshManager>,
    pub memory: Arc<RoutedMemoryStore>,
    pub pi: PiRuntime,
    pub data_dir: PathBuf,
    pub workspace_host: Option<Arc<dyn WorkspaceHost>>,
    pub(crate) workspace_documents: Option<PathBuf>,
    pub workspace_write_locks: Arc<WorkspaceWriteLocks>,
    pub background_tracker: Arc<BackgroundTaskTracker>,
    pub(crate) video_exports: Arc<drivers::video_export::VideoExports>,
    pub(crate) account: Arc<AccountService>,
    event_log: Arc<EventReplayLog>,
    pub(crate) startup_cleanup: Arc<StartupCleanupHandle>,
    pub(crate) terminal_shutdown: tokio::sync::watch::Sender<bool>,
    pub(crate) terminal_requests: Arc<Mutex<HashSet<String>>>,
    pub(crate) workspace_dirty_cache: Arc<crate::dispatch_files::WorkspaceDirtyCache>,
}

fn resolve_documents_dir(data_dir: &Path, test_mode: bool) -> Option<PathBuf> {
    if let Some(root) = kernel::env::WORKSPACE_DOCUMENTS_DIR.get() {
        return Some(PathBuf::from(root));
    }
    if test_mode {
        return Some(data_dir.join("Documents"));
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSFileManager, NSSearchPathDirectory, NSSearchPathDomainMask};
        NSFileManager::defaultManager()
            .URLsForDirectory_inDomains(
                NSSearchPathDirectory::DocumentDirectory,
                NSSearchPathDomainMask::UserDomainMask,
            )
            .firstObject()
            .and_then(|url| url.path())
            .map(|p| PathBuf::from(p.to_string()))
    }
    #[cfg(not(target_os = "macos"))]
    {
        dirs::document_dir()
    }
}

impl AppContext {
    pub fn open(db_path: impl AsRef<Path>) -> AppResult<Self> {
        Self::open_with_secret_mode(db_path, SecretBackendMode::from_entrypoint_env()?)
    }

    pub fn open_with_secret_mode(
        db_path: impl AsRef<Path>,
        secret_mode: SecretBackendMode,
    ) -> AppResult<Self> {
        Self::open_with_computer(db_path, secret_mode, None)
    }

    /// Creates the native shell context with its local desktop driver.
    pub fn open_desktop(
        db_path: impl AsRef<Path>,
        secret_mode: SecretBackendMode,
    ) -> AppResult<Self> {
        Self::open_with_computer(db_path, secret_mode, Some(Arc::new(CuaDriver::default())))
    }

    pub(crate) fn open_with_computer(
        db_path: impl AsRef<Path>,
        secret_mode: SecretBackendMode,
        computer: Option<Arc<dyn ComputerDriver>>,
    ) -> AppResult<Self> {
        #[cfg(not(feature = "test-gateway"))]
        if kernel::env::TEST_GATEWAY_ADDR.get()?.is_some() {
            return Err(AppError::InvalidInput(
                "A loopback test gateway requires a server built with the test-gateway feature"
                    .into(),
            ));
        }
        let db_path_ref = db_path.as_ref();
        let data_dir = db_path_ref
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let sqlite = SqliteStore::open_with_secret_mode(db_path_ref, secret_mode)?;
        sqlite.recover_published_workspaces(
            &core::guard::workspace_files::create_reserved_directory,
        )?;
        let test_mode = kernel::env::TEST_MODE.get()?;
        #[cfg(not(feature = "test-gateway"))]
        let model_client = HttpModelClient::production()?;
        #[cfg(feature = "test-gateway")]
        let model_client = match kernel::env::TEST_GATEWAY_ADDR.get()? {
            None => HttpModelClient::production()?,
            Some(_) if !test_mode => {
                return Err(AppError::InvalidInput(format!(
                    "The test gateway requires {}=1",
                    kernel::env::TEST_MODE.name
                )));
            }
            Some(addr) => HttpModelClient::for_loopback(addr.parse().map_err(|_| {
                kernel::env::TEST_GATEWAY_ADDR.invalid("a numeric loopback socket address")
            })?)?,
        };
        let documents = resolve_documents_dir(&data_dir, test_mode);
        Self::compose(
            Arc::new(sqlite),
            model_client,
            Arc::new(EgoLiteDriver::default()),
            Arc::new(SystemSshExecutor::default()),
            computer,
            data_dir.join("palaces"),
            data_dir,
            documents,
        )
    }

    pub fn open_in_memory() -> AppResult<Self> {
        Ok(Self::with_ports(
            Arc::new(SqliteStore::open_in_memory()?),
            HttpModelClient::production()?,
            Arc::new(EgoLiteDriver::new(EgoLiteConfig::test_isolated())),
            Arc::new(SystemSshExecutor::default()),
        ))
    }

    pub fn with_ports(
        store: Arc<SqliteStore>,
        model_client: HttpModelClient,
        browser: Arc<dyn BrowserDriver>,
        ssh_driver: Arc<dyn SshDriver>,
    ) -> Self {
        let base = std::env::temp_dir().join(format!("noexp-mem-{}", Uuid::new_v4()));
        Self::with_ports_and_dirs(
            store,
            model_client,
            browser,
            ssh_driver,
            base.join("palaces"),
            base.join("secrets"),
        )
        .expect("ephemeral temp memory router initialization")
    }

    pub fn with_ports_and_dirs(
        store: Arc<SqliteStore>,
        model_client: HttpModelClient,
        browser: Arc<dyn BrowserDriver>,
        ssh_driver: Arc<dyn SshDriver>,
        palaces_dir: impl AsRef<Path>,
        secrets_dir: impl AsRef<Path>,
    ) -> AppResult<Self> {
        let documents = secrets_dir.as_ref().join("Documents");
        Self::compose(
            store,
            model_client,
            browser,
            ssh_driver,
            None,
            palaces_dir,
            secrets_dir,
            Some(documents),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn compose(
        store: Arc<SqliteStore>,
        model_client: HttpModelClient,
        browser: Arc<dyn BrowserDriver>,
        ssh_driver: Arc<dyn SshDriver>,
        computer: Option<Arc<dyn ComputerDriver>>,
        palaces_dir: impl AsRef<Path>,
        secrets_dir: impl AsRef<Path>,
        workspace_documents: Option<PathBuf>,
    ) -> AppResult<Self> {
        crate::command_registry::validate_command_registry()?;
        let account = Arc::new(AccountService::new(model_client.account_client())?);
        let raw_model_client = model_client.clone();
        let model_client: Arc<dyn ModelClient> = Arc::new(model_client);

        let rec = store.recover_startup_state()?;
        let inflight_dir = secrets_dir.as_ref().join("pi").join("inflight");
        for ir in &rec.interrupted_runs {
            if !ir.message_id.is_empty() {
                let journal_path = inflight_dir.join(format!("{}.stream", ir.message_id));
                if let Ok(recovered) = std::fs::read_to_string(&journal_path) {
                    if !recovered.is_empty() {
                        let _updated = store.update_message_content_and_usage(
                            &ir.message_id,
                            &recovered,
                            None,
                            None,
                        );
                    }
                }
            }
        }
        let _cleaned = std::fs::remove_dir_all(&inflight_dir);
        if !rec.interrupted_runs.is_empty() {
            let run_ids: Vec<&str> = rec
                .interrupted_runs
                .iter()
                .map(|r| r.run_id.as_str())
                .collect();
            tracing::warn!(
                code = "RUN-056",
                recovered_count = run_ids.len(),
                ?run_ids,
                "Recovered interrupted in-progress runs on startup (R5); waiting for user Continue"
            );
        }
        debug_assert_eq!(
            rec.in_progress_run_count, 0,
            "RUN-055: in_progress_run_count={}",
            rec.in_progress_run_count
        );
        if rec.in_progress_run_count != 0 {
            return Err(AppError::bug(
                "RUN-055",
                format!(
                    "Startup crash recovery invariant violated: expected in_progress_run_count == 0, found {}",
                    rec.in_progress_run_count
                ),
                file!(),
                line!(),
            ));
        }
        if !rec.interrupted_fanouts.is_empty() {
            let session_ids: Vec<&str> = rec
                .interrupted_fanouts
                .iter()
                .map(|s| s.session_id.as_str())
                .collect();
            tracing::warn!(
                code = "RUN-057",
                recovered_count = session_ids.len(),
                ?session_ids,
                "Recovered interrupted in-progress prompt fanout sessions on startup (R5/R15)"
            );
        }
        if !rec.orphaned_queued_messages.is_empty() {
            let queued_message_ids: Vec<&str> = rec
                .orphaned_queued_messages
                .iter()
                .map(|q| q.id.as_str())
                .collect();
            tracing::error!(code = "RUN-075", recovered_count = queued_message_ids.len(), ?queued_message_ids, "Startup invariant defect: found dispatched queued message(s) without a recorded run; recovered back to pending and paused queue");
        }

        let approval_gate = Arc::new(AskGate::new());
        let event_log = Arc::new(EventReplayLog::new());
        let ssh_log = Arc::clone(&event_log);
        let ssh_sink: Arc<dyn EventSink> = Arc::new(move |ev: RunEvent| {
            let _seq = ssh_log.publish(ev);
        });
        let ssh = Arc::new(SshManager::new(store.clone(), ssh_driver).with_status_sink(ssh_sink));
        let data_dir = secrets_dir.as_ref().to_path_buf();
        let startup_cleanup = StartupCleanupHandle::new(data_dir.clone());
        let memory = Arc::new(RoutedMemoryStore::open(
            Arc::clone(&store),
            palaces_dir,
            secrets_dir,
        )?);
        let workspace_host_dyn: Arc<dyn WorkspaceHost> =
            Arc::new(LocalWorkspaceHost::with_data_dir(data_dir.clone()));

        let _migrated = migrate_legacy_conversations_on_startup(
            &store,
            &PiRuntimePaths::from_data_dir(&data_dir),
        )?;
        let credentials = Arc::new(AppCredentialProvider::new(
            Arc::clone(&store),
            Arc::clone(&account),
        ));
        let pi = PiRuntime::new(
            Arc::clone(&store),
            raw_model_client,
            Arc::clone(&model_client),
            credentials,
            &data_dir,
            Arc::clone(&browser),
            Arc::clone(&ssh),
            Arc::clone(&memory),
            Arc::clone(&approval_gate),
            Some(Arc::clone(&workspace_host_dyn)),
            Arc::new(core::tools::ComputerControl::default()),
        )?;
        if let Some(driver) = computer {
            pi.set_computer_driver(driver);
        }
        let ctx = Self {
            store,
            model_client,
            browser,
            approval_gate,
            ssh,
            memory,
            pi,
            data_dir,
            workspace_host: Some(workspace_host_dyn),
            workspace_documents,
            workspace_write_locks: Arc::default(),
            background_tracker: Arc::new(BackgroundTaskTracker::new()),
            video_exports: Arc::default(),
            account,
            event_log,
            startup_cleanup,
            terminal_shutdown: tokio::sync::watch::channel(false).0,
            terminal_requests: Arc::new(Mutex::new(HashSet::new())),
            workspace_dirty_cache: Arc::default(),
        };
        ctx.recover_history_on_open()?;
        ctx.bind_catalog_persistence(Arc::new(SqliteCatalogPersistence {
            store: Arc::clone(&ctx.store),
        }));
        Ok(ctx)
    }

    // integration-test-hook: crates/app/tests/workspace_dispatch.rs
    pub fn with_workspace_host(mut self, host: Arc<dyn WorkspaceHost>) -> Self {
        self.pi.set_workspace_host(Arc::clone(&host));
        self.workspace_host = Some(host);
        self
    }

    // integration-test-hook: crates/app/tests/computer_use_e2e.rs
    pub fn with_computer_driver(self, driver: Arc<dyn ComputerDriver>) -> Self {
        self.pi.set_computer_driver(driver);
        self
    }

    pub fn subscribe_events_from(&self, since_stream_id: Option<u64>) -> EventSubscription {
        self.event_log.subscribe_from(since_stream_id)
    }

    pub fn replay_events(
        &self,
        run_id: Option<&str>,
        since_seq: Option<u64>,
        since_stream_id: Option<u64>,
    ) -> EventReplayBatch {
        self.event_log.replay(run_id, since_seq, since_stream_id)
    }

    pub fn broadcast_sink(&self) -> Arc<dyn EventSink> {
        let log = Arc::clone(&self.event_log);
        Arc::new(move |event: RunEvent| {
            let _sequenced = log.publish(event);
        })
    }

    /// Starts the persistent background Tokio scheduler loop for this `AppContext`.
    pub fn start_scheduler(
        &self,
        poll_interval: std::time::Duration,
    ) -> crate::scheduler::SchedulerHandle {
        self.spawn_startup_cleanup();
        crate::scheduler::spawn_scheduler_loop(self.clone(), poll_interval)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel::{ModelProviderConfig, ModelSpec, ProviderApiKind, ReasoningEffort};
    use net::sse::CatalogPersistence;

    fn provider() -> ModelProviderConfig {
        ModelProviderConfig {
            id: "deepseek".into(),
            name: "DeepSeek".into(),
            base_url: kernel::DEFAULT_DEEPSEEK_BASE_URL.into(),
            api_kind: ProviderApiKind::OpenAiCompletions,
            enabled: true,
            api_key: String::new(),
            has_api_key: false,
        }
    }

    fn spec(id: &str, provider_id: &str) -> ModelSpec {
        ModelSpec {
            id: id.into(),
            name: id.into(),
            provider: "test".into(),
            provider_id: provider_id.into(),
            context_window: Some(128_000),
            kind: kernel::ModelKind::Chat,
            is_estimated: false,
            supported_efforts: vec![ReasoningEffort::Default],
            default_effort: Some(ReasoningEffort::Default),
            unsupported_efforts: Vec::new(),
        }
    }

    #[test]
    fn provider_catalog_cache_is_origin_scoped_and_noexp_keeps_model_directory() {
        let store = Arc::new(SqliteStore::open_in_memory().expect("store"));
        crate::pi::credentials::seed_provider_for_tests(&store, &provider())
            .expect("save provider");
        let persistence = SqliteCatalogPersistence {
            store: Arc::clone(&store),
        };

        let deepseek = vec![spec("deepseek/deepseek-chat", "deepseek")];
        persistence.save(
            "https://api.deepseek.com/v1",
            "provider-key-hash",
            &deepseek,
        );
        assert_eq!(
            persistence
                .load("https://api.deepseek.com/v2", "provider-key-hash")
                .expect("load provider cache"),
            deepseek
        );
        assert_eq!(
            store
                .load_provider_catalog_cache("deepseek")
                .expect("provider cache"),
            deepseek
        );
        assert!(store
            .load_model_catalog_cache()
            .expect("noexp cache")
            .is_empty());

        persistence.clear("https://api.deepseek.com/v1", "provider-key-hash");
        assert!(persistence
            .load("https://api.deepseek.com/v1", "provider-key-hash")
            .is_none());

        let noexp = vec![spec(kernel::DEFAULT_MODEL_ID, "noexp")];
        persistence.save(kernel::DEFAULT_GATEWAY_URL, "noexp-key-hash", &noexp);
        assert_eq!(
            persistence
                .load(kernel::DEFAULT_GATEWAY_URL, "noexp-key-hash")
                .expect("load noexp cache"),
            noexp
        );
        assert_eq!(
            store.load_model_catalog_cache().expect("model directory"),
            noexp
        );
        assert!(store
            .load_provider_catalog_cache("deepseek")
            .expect("provider cache cleared")
            .is_empty());

        let luna = vec![
            spec(kernel::DEFAULT_MODEL_ID, "noexp"),
            spec("gpt-6-luna", "noexp"),
        ];
        persistence.save(kernel::DEFAULT_GATEWAY_URL, "noexp-key-hash", &luna);
        persistence.clear(kernel::DEFAULT_GATEWAY_URL, "noexp-key-hash");
        assert!(persistence
            .load(kernel::DEFAULT_GATEWAY_URL, "noexp-key-hash")
            .is_none());
        store
            .create_conversation(Some("Keep Synced".into()), Some("gpt-6-luna".into()), None)
            .expect("clearing SWR cache must preserve last synced model_directory IDs");
    }
}

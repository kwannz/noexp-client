use std::path::{Path, PathBuf};
use std::sync::Arc;

use uuid::Uuid;

use core::orchestrate::FanoutController;
use core::{AskGate, RunEngine, SshManager};
use drivers::{
    AgentDesktopDriver, EgoLiteConfig, EgoLiteDriver, LocalWorkspaceHost, McpStdioPluginHost,
    SystemSshExecutor,
};
use kernel::{
    AppError, AppResult, BrowserDriver, ComputerDriver, EventSink, MemoryStore, ModelClient,
    PluginHost, RunEvent, SshDriver, WorkspaceHost,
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
use crate::startup_cleanup::StartupCleanupFailure;

/// Single composition root wiring all backend crates (`store`, `net`, `drivers`, `core`)
/// for both `desktop` (Tauri) and `server` (HTTP) shells.
#[derive(Clone)]
pub struct AppContext {
    /// The one store; it coerces to `Arc<dyn Store>` wherever `core` takes the port.
    pub store: Arc<SqliteStore>,
    pub model_client: Arc<dyn ModelClient>,
    pub browser: Arc<dyn BrowserDriver>,
    pub approval_gate: Arc<AskGate>,
    pub ssh: Arc<SshManager>,
    pub memory: Arc<RoutedMemoryStore>,
    pub pi: PiRuntime,
    pub runner: RunEngine,
    pub fanout: FanoutController,
    pub group_chat: core::orchestrate::group_chat::GroupChat,
    pub data_dir: PathBuf,
    pub mcp_plugin_host: Arc<McpStdioPluginHost>,
    pub plugin_host: Option<Arc<dyn PluginHost>>,
    pub workspace_host: Option<Arc<dyn WorkspaceHost>>,
    pub background_tracker: Arc<BackgroundTaskTracker>,
    /// The video studio's FFmpeg export in progress, if any (CREAO-14).
    pub(crate) video_exports: Arc<drivers::video_export::VideoExports>,
    /// NOEXP account sign-in (ACCT-SIGNIN-01), on the model client's gateway origin.
    pub(crate) account: Arc<AccountService>,
    event_log: Arc<EventReplayLog>,
    /// Steps of the startup orphan worktree cleanup that failed, shown to the user (INFRA-07b).
    pub(crate) startup_cleanup_failures: Arc<Vec<StartupCleanupFailure>>,
}

fn default_ephemeral_memory_dirs() -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("noexp-mem-{}", Uuid::new_v4()));
    (base.join("palaces"), base.join("secrets"))
}

impl AppContext {
    pub fn open(db_path: impl AsRef<Path>) -> AppResult<Self> {
        let mode = SecretBackendMode::from_non_entrypoint_env()?;
        Self::open_with_secret_mode(db_path, mode)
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
        Self::open_with_computer(
            db_path,
            secret_mode,
            Some(Arc::new(AgentDesktopDriver::default())),
        )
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
        let data_dir = match db_path_ref.parent().filter(|p| !p.as_os_str().is_empty()) {
            Some(parent) => parent.to_path_buf(),
            None => PathBuf::from("."),
        };
        let sqlite = SqliteStore::open_with_secret_mode(db_path_ref, secret_mode)?;
        sqlite.recover_published_workspaces(
            &core::guard::workspace_files::create_reserved_directory,
        )?;
        let store = Arc::new(sqlite);
        let test_mode = kernel::env::TEST_MODE.get()?;
        #[cfg(not(feature = "test-gateway"))]
        let model_client = HttpModelClient::production()?;
        #[cfg(feature = "test-gateway")]
        let model_client = match kernel::env::TEST_GATEWAY_ADDR.get()? {
            None => HttpModelClient::production()?,
            Some(address) => {
                if !test_mode {
                    return Err(AppError::InvalidInput(format!(
                        "The test gateway requires {}=1",
                        kernel::env::TEST_MODE.name
                    )));
                }
                let address = address.parse().map_err(|_| {
                    kernel::env::TEST_GATEWAY_ADDR.invalid("a numeric loopback socket address")
                })?;
                HttpModelClient::for_loopback(address)?
            }
        };
        let browser: Arc<dyn BrowserDriver> = Arc::new(EgoLiteDriver::default());
        let ssh_driver: Arc<dyn SshDriver> = Arc::new(SystemSshExecutor::default());
        let documents = match kernel::env::WORKSPACE_DOCUMENTS_DIR.get() {
            Some(root) => Some(PathBuf::from(root)),
            None if test_mode => Some(data_dir.join("Documents")),
            None => {
                #[cfg(target_os = "macos")]
                {
                    use objc2_foundation::{
                        NSFileManager, NSSearchPathDirectory, NSSearchPathDomainMask,
                    };
                    NSFileManager::defaultManager()
                        .URLsForDirectory_inDomains(
                            NSSearchPathDirectory::DocumentDirectory,
                            NSSearchPathDomainMask::UserDomainMask,
                        )
                        .firstObject()
                        .and_then(|url| url.path())
                        .map(|path| PathBuf::from(path.to_string()))
                }
                #[cfg(not(target_os = "macos"))]
                {
                    dirs::document_dir()
                }
            }
        };
        Self::compose(
            store,
            model_client,
            browser,
            ssh_driver,
            computer,
            data_dir.join("palaces"),
            data_dir,
            documents,
        )
    }

    pub fn open_in_memory() -> AppResult<Self> {
        let store = Arc::new(SqliteStore::open_in_memory()?);
        let model_client = HttpModelClient::production()?;
        let browser: Arc<dyn BrowserDriver> =
            Arc::new(EgoLiteDriver::new(EgoLiteConfig::test_isolated()));
        let ssh_driver: Arc<dyn SshDriver> = Arc::new(SystemSshExecutor::default());
        Ok(Self::with_ports(store, model_client, browser, ssh_driver))
    }

    pub fn with_ports(
        store: Arc<SqliteStore>,
        model_client: HttpModelClient,
        browser: Arc<dyn BrowserDriver>,
        ssh_driver: Arc<dyn SshDriver>,
    ) -> Self {
        let (palaces_dir, secrets_dir) = default_ephemeral_memory_dirs();
        Self::with_ports_and_dirs(
            store,
            model_client,
            browser,
            ssh_driver,
            palaces_dir,
            secrets_dir,
        )
        .expect("ephemeral temp memory router initialization")
    }

    /// The model client also gives the account API its gateway origin, so both always talk to
    /// the same gateway (the build's, or the loopback test peer).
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
        // Card 2.3 / M12 #4, HOTSPOT-CMD-01: every Command variant is declared exactly once.
        crate::command_registry::validate_command_registry()?;
        let account = Arc::new(AccountService::new(model_client.account_client())?);
        let raw_model_client = model_client.clone();
        let model_client: Arc<dyn ModelClient> = Arc::new(model_client);

        // R5 Startup Crash Recovery (Card 1.7 / M18): transition any lingering in-progress
        // runs to `interrupted` without auto-continuing, and assert zero remain in-progress.
        let recovered_runs = store.recover_interrupted_runs()?;
        if !recovered_runs.is_empty() {
            let run_ids: Vec<&str> = recovered_runs.iter().map(|r| r.run_id.as_str()).collect();
            tracing::warn!(
                code = "RUN-056",
                recovered_count = recovered_runs.len(),
                run_ids = ?run_ids,
                "Recovered interrupted in-progress runs on startup (R5); waiting for user Continue"
            );
        }
        let in_progress_run_count = store.count_in_progress_runs()?;
        debug_assert_eq!(
            in_progress_run_count, 0,
            "RUN-055: startup recovery invariant violated: in_progress_run_count={in_progress_run_count}"
        );
        if in_progress_run_count != 0 {
            return Err(AppError::bug(
                "RUN-055",
                format!(
                    "Startup crash recovery invariant violated: expected in_progress_run_count == 0, found {in_progress_run_count}"
                ),
                file!(),
                line!(),
            ));
        }

        let recovered_fanouts = store.recover_interrupted_fanouts()?;
        if !recovered_fanouts.is_empty() {
            let session_ids: Vec<&str> = recovered_fanouts
                .iter()
                .map(|s| s.session_id.as_str())
                .collect();
            tracing::warn!(
                code = "RUN-057",
                recovered_count = recovered_fanouts.len(),
                session_ids = ?session_ids,
                "Recovered interrupted in-progress prompt fanout sessions on startup (R5/R15)"
            );
        }

        // R5 + R6 Startup Queue Invariant Check: detect and recover any `dispatched` queued
        // messages that lack a valid recorded run in `runs`, pausing their queues safely.
        let recovered_queue_items = store.recover_orphaned_dispatched_messages()?;
        if !recovered_queue_items.is_empty() {
            let ids: Vec<&str> = recovered_queue_items
                .iter()
                .map(|q| q.id.as_str())
                .collect();
            tracing::error!(
                code = "RUN-075",
                recovered_count = recovered_queue_items.len(),
                queued_message_ids = ?ids,
                "Startup invariant defect: found dispatched queued message(s) without a recorded run; recovered back to pending and paused queue"
            );
        }

        let approval_gate = Arc::new(AskGate::new());
        let background_tracker = Arc::new(BackgroundTaskTracker::new());
        let event_log = Arc::new(EventReplayLog::new());
        let ssh_log = Arc::clone(&event_log);
        let ssh_status_sink: Arc<dyn EventSink> = Arc::new(move |event: RunEvent| {
            let _sequenced = ssh_log.publish(event);
        });
        let ssh =
            Arc::new(SshManager::new(store.clone(), ssh_driver).with_status_sink(ssh_status_sink));
        let data_dir = secrets_dir.as_ref().to_path_buf();
        // R2 + R5 Startup Orphan Worktree Cleanup: remove any lingering `<data_dir>/worktrees/*`
        // left behind by previously crashed sub-runs before serving requests.
        let orphan_cleanup = drivers::cleanup_orphaned_worktrees_sync(&data_dir);
        if orphan_cleanup.cleaned > 0 {
            tracing::info!(
                code = "WKS-040",
                cleaned_orphans = orphan_cleanup.cleaned,
                data_dir = %data_dir.display(),
                "Cleaned orphaned sub-run worktrees during startup recovery"
            );
        }
        // INFRA-07-WT: a failed cleanup step leaves a worktree, branch or directory behind. It is
        // logged and kept for the app to show the user (INFRA-07b).
        for failure in &orphan_cleanup.failures {
            tracing::warn!(
                code = "WKS-040",
                worktree = %failure.path.display(),
                step = ?failure.step,
                repository = ?failure.repository,
                branch = ?failure.branch,
                error = %failure.detail,
                "Startup orphan worktree cleanup incomplete; the leftover stays until removed"
            );
        }
        let memory = Arc::new(RoutedMemoryStore::open(
            Arc::clone(&store),
            palaces_dir,
            secrets_dir,
        )?);
        let mcp_plugin_host = Arc::new(McpStdioPluginHost::new());
        let plugin_host_dyn: Arc<dyn PluginHost> =
            Arc::clone(&mcp_plugin_host) as Arc<dyn PluginHost>;
        let workspace_host_dyn: Arc<dyn WorkspaceHost> =
            Arc::new(LocalWorkspaceHost::with_data_dir(data_dir.clone()));
        let wakeup_log = Arc::clone(&event_log);
        let wakeup_tracker = Arc::clone(&background_tracker);
        let wakeup_sink: Arc<dyn EventSink> = Arc::new(move |event: RunEvent| {
            if let RunEvent::BackgroundTaskUpdated(ref info) = event {
                wakeup_tracker.record_external_task(info.clone());
            }
            let _sequenced = wakeup_log.publish(event);
        });
        let runner = RunEngine::new(
            Arc::clone(&model_client),
            store.clone(),
            Arc::clone(&browser),
            Arc::clone(&approval_gate),
            Arc::clone(&ssh),
        )
        .with_memory_store(Arc::clone(&memory) as Arc<dyn MemoryStore>)
        .with_plugin_host(Arc::clone(&plugin_host_dyn))
        .with_workspace_documents(workspace_documents)
        .with_workspace_host(Arc::clone(&workspace_host_dyn))
        .with_data_dir(data_dir.clone())
        .with_wakeup_sink(Arc::clone(&wakeup_sink));
        let runner = match computer.clone() {
            Some(driver) => runner.with_computer_driver(driver),
            None => runner,
        };
        let runner = core::orchestrate::wire_orchestrator(runner);

        let pi_paths = PiRuntimePaths::from_data_dir(&data_dir);
        let _migrated = migrate_legacy_conversations_on_startup(&store, &pi_paths)?;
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
        // Persist PLG-011 protocol defects (including asynchronous post-response duplicate JSON-RPC
        // IDs) into SQLite; the next run reads its plugin tool snapshot from there.
        {
            let store_for_defect = Arc::clone(&store);
            mcp_plugin_host.set_defect_listener(Arc::new(move |plugin_id, reason| {
                match store_for_defect.get_plugin(plugin_id) {
                    Ok(mut rec) => {
                        rec.status = kernel::PluginStatus::Disabled;
                        rec.last_error = Some(reason.to_string());
                        if let Err(err) = store_for_defect.upsert_plugin(&rec) {
                            tracing::warn!(
                                module = "PLG",
                                code = %err.code(),
                                plugin_id = %plugin_id,
                                error = %err,
                                "Failed to persist Disabled status on async PLG-011 protocol defect"
                            );
                        }
                    }
                    Err(err) => {
                        tracing::warn!(
                            module = "PLG",
                            code = %err.code(),
                            plugin_id = %plugin_id,
                            error = %err,
                            "Failed to load plugin record on async PLG-011 protocol defect"
                        );
                    }
                }
            }));
        }
        // R5 + R11 startup cleanliness: ensure zero lingering background commands on startup.
        let _cleaned_bg = runner.background_commands().stop_all();
        Ok(Self {
            store,
            model_client,
            browser,
            approval_gate,
            ssh,
            memory,
            pi,
            runner,
            fanout: FanoutController::new(),
            group_chat: Default::default(),
            data_dir,
            mcp_plugin_host,
            plugin_host: Some(plugin_host_dyn),
            workspace_host: Some(workspace_host_dyn),
            background_tracker,
            video_exports: Arc::default(),
            account,
            event_log,
            startup_cleanup_failures: Arc::new(
                orphan_cleanup.failures.iter().map(Into::into).collect(),
            ),
        })
    }

    pub fn with_plugin_host(mut self, host: Arc<dyn PluginHost>) -> Self {
        self.runner = self.runner.with_plugin_host(Arc::clone(&host));
        self.plugin_host = Some(host);
        self
    }

    pub fn with_workspace_host(mut self, host: Arc<dyn WorkspaceHost>) -> Self {
        self.pi.set_workspace_host(Arc::clone(&host));
        self.runner = self.runner.with_workspace_host(Arc::clone(&host));
        self.workspace_host = Some(host);
        self
    }

    pub fn with_computer_driver(mut self, driver: Arc<dyn ComputerDriver>) -> Self {
        self.pi.set_computer_driver(Arc::clone(&driver));
        self.runner = self.runner.with_computer_driver(driver);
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
        crate::scheduler::spawn_scheduler_loop(self.clone(), poll_interval)
    }
}

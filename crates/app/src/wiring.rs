use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::broadcast;
use uuid::Uuid;

use core::{ApprovalGate, HarnessRunner, SshManager};
use drivers::{
    EgoLiteConfig, EgoLiteDriver, LocalWorkspaceHost, McpStdioPluginHost, SystemSshExecutor,
};
use kernel::{
    AppResult, BrowserDriver, EventSink, HarnessEvent, MemoryStore, ModelClient, PluginHost,
    SshDriver, Store, WorkspaceHost,
};
use net::HttpModelClient;
use store::{SecretBackendMode, SqliteStore};

use crate::background_tracker::BackgroundTaskTracker;
use crate::memory_router::RoutedMemoryStore;

/// Single composition root wiring all backend crates (`store`, `net`, `drivers`, `core`)
/// for both `desktop` (Tauri) and `server` (HTTP) shells.
#[derive(Clone)]
pub struct AppContext {
    pub store: Arc<dyn Store>,
    pub model_client: Arc<dyn ModelClient>,
    pub browser: Arc<dyn BrowserDriver>,
    pub approval_gate: Arc<ApprovalGate>,
    pub ssh: Arc<SshManager>,
    pub memory: Arc<RoutedMemoryStore>,
    pub runner: HarnessRunner,
    pub data_dir: PathBuf,
    pub mcp_plugin_host: Arc<McpStdioPluginHost>,
    pub plugin_host: Option<Arc<dyn PluginHost>>,
    pub workspace_host: Option<Arc<dyn WorkspaceHost>>,
    pub background_tracker: Arc<BackgroundTaskTracker>,
    events_tx: broadcast::Sender<HarnessEvent>,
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
        let db_path_ref = db_path.as_ref();
        let data_dir = match db_path_ref.parent().filter(|p| !p.as_os_str().is_empty()) {
            Some(parent) => parent.to_path_buf(),
            None => PathBuf::from("."),
        };
        let sqlite = SqliteStore::open_with_secret_mode(db_path_ref, secret_mode)?;
        let store: Arc<dyn Store> = Arc::new(sqlite);
        let model_client: Arc<dyn ModelClient> = Arc::new(HttpModelClient::default());
        let browser: Arc<dyn BrowserDriver> = Arc::new(EgoLiteDriver::default());
        let ssh_driver: Arc<dyn SshDriver> = Arc::new(SystemSshExecutor::default());
        Self::with_ports_and_dirs(
            store,
            model_client,
            browser,
            ssh_driver,
            data_dir.join("palaces"),
            data_dir,
        )
    }

    pub fn open_in_memory() -> AppResult<Self> {
        let sqlite = SqliteStore::open_in_memory()?;
        let store: Arc<dyn Store> = Arc::new(sqlite);
        let model_client: Arc<dyn ModelClient> = Arc::new(HttpModelClient::default());
        let browser: Arc<dyn BrowserDriver> =
            Arc::new(EgoLiteDriver::new(EgoLiteConfig::test_isolated()));
        let ssh_driver: Arc<dyn SshDriver> = Arc::new(SystemSshExecutor::default());
        Ok(Self::with_ports(store, model_client, browser, ssh_driver))
    }

    pub fn from_store(store: Arc<dyn Store>) -> Self {
        let model_client: Arc<dyn ModelClient> = Arc::new(HttpModelClient::default());
        let browser: Arc<dyn BrowserDriver> = Arc::new(EgoLiteDriver::default());
        let ssh_driver: Arc<dyn SshDriver> = Arc::new(SystemSshExecutor::default());
        Self::with_ports(store, model_client, browser, ssh_driver)
    }

    pub fn with_ports(
        store: Arc<dyn Store>,
        model_client: Arc<dyn ModelClient>,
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

    pub fn with_ports_and_dirs(
        store: Arc<dyn Store>,
        model_client: Arc<dyn ModelClient>,
        browser: Arc<dyn BrowserDriver>,
        ssh_driver: Arc<dyn SshDriver>,
        palaces_dir: impl AsRef<Path>,
        secrets_dir: impl AsRef<Path>,
    ) -> AppResult<Self> {
        let approval_gate = Arc::new(ApprovalGate::new());
        let ssh = Arc::new(SshManager::new(Arc::clone(&store), ssh_driver));
        let data_dir = secrets_dir.as_ref().to_path_buf();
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
        let runner = core::orchestrate::wire_orchestrator(
            HarnessRunner::new(
                Arc::clone(&model_client),
                Arc::clone(&store),
                Arc::clone(&browser),
                Arc::clone(&approval_gate),
                Arc::clone(&ssh),
            )
            .with_memory_store(Arc::clone(&memory) as Arc<dyn MemoryStore>)
            .with_embedder(memory.embedder_arc())
            .with_plugin_host(Arc::clone(&plugin_host_dyn))
            .with_workspace_host(Arc::clone(&workspace_host_dyn)),
        );
        let (events_tx, _) = broadcast::channel(512);
        Ok(Self {
            store,
            model_client,
            browser,
            approval_gate,
            ssh,
            memory,
            runner,
            data_dir,
            mcp_plugin_host,
            plugin_host: Some(plugin_host_dyn),
            workspace_host: Some(workspace_host_dyn),
            background_tracker: Arc::new(BackgroundTaskTracker::new()),
            events_tx,
        })
    }

    pub fn with_plugin_host(mut self, host: Arc<dyn PluginHost>) -> Self {
        self.runner = self.runner.with_plugin_host(Arc::clone(&host));
        self.plugin_host = Some(host);
        self
    }

    pub fn with_workspace_host(mut self, host: Arc<dyn WorkspaceHost>) -> Self {
        self.runner = self.runner.with_workspace_host(Arc::clone(&host));
        self.workspace_host = Some(host);
        self
    }

    pub fn subscribe_events(&self) -> broadcast::Receiver<HarnessEvent> {
        self.events_tx.subscribe()
    }

    pub fn broadcast_sink(&self) -> Arc<dyn EventSink> {
        let tx = self.events_tx.clone();
        Arc::new(move |event: HarnessEvent| {
            if let Err(err) = tx.send(event) {
                tracing::debug!(
                    code = "APP-001",
                    error = %err,
                    "Dropped broadcast event because no SSE subscribers are connected"
                );
            }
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

use std::path::Path;
use std::sync::Arc;

use tokio::sync::broadcast;

use core::{ApprovalGate, HarnessRunner, SshManager};
use drivers::{EgoLiteDriver, SystemSshExecutor};
use kernel::{AppResult, BrowserDriver, EventSink, HarnessEvent, ModelClient, SshDriver, Store};
use net::HttpModelClient;
use store::SqliteStore;

/// Single composition root wiring all backend crates (`store`, `net`, `drivers`, `core`)
/// for both `desktop` (Tauri) and `server` (HTTP) shells.
#[derive(Clone)]
pub struct AppContext {
    pub store: Arc<dyn Store>,
    pub model_client: Arc<dyn ModelClient>,
    pub browser: Arc<dyn BrowserDriver>,
    pub approval_gate: Arc<ApprovalGate>,
    pub ssh: Arc<SshManager>,
    pub runner: HarnessRunner,
    events_tx: broadcast::Sender<HarnessEvent>,
}

impl AppContext {
    pub fn open(db_path: impl AsRef<Path>) -> AppResult<Self> {
        let sqlite = SqliteStore::open(db_path)?;
        Ok(Self::from_store(Arc::new(sqlite)))
    }

    pub fn open_in_memory() -> AppResult<Self> {
        let sqlite = SqliteStore::open_in_memory()?;
        Ok(Self::from_store(Arc::new(sqlite)))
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
        let approval_gate = Arc::new(ApprovalGate::new());
        let ssh = Arc::new(SshManager::new(Arc::clone(&store), ssh_driver));
        let runner = HarnessRunner::new(
            Arc::clone(&model_client),
            Arc::clone(&store),
            Arc::clone(&browser),
            Arc::clone(&approval_gate),
            Arc::clone(&ssh),
        );
        let (events_tx, _) = broadcast::channel(512);
        Self {
            store,
            model_client,
            browser,
            approval_gate,
            ssh,
            runner,
            events_tx,
        }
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
}

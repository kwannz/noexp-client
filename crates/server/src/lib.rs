pub mod auth;
pub mod middleware;
pub mod preview;
pub mod routes;
pub mod routes_monitor;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use app::{
    init_logging, AppContext, InstanceLock, SchedulerHandle, DEFAULT_DB_FILE_NAME,
    DEFAULT_SCHEDULER_POLL_SECS,
};
use kernel::{AppError, AppResult};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::auth::AuthManager;
use crate::middleware::HostOriginPolicy;
use crate::routes::{build_router, ServerState};

pub const DEFAULT_SERVER_PORT: u16 = 1421;
pub const ENV_NOEXP_DIST_DIR: &str = "NOEXP_DIST_DIR";

/// Resolves the frontend `dist` directory in priority order:
/// 1. `NOEXP_DIST_DIR` environment variable (if set and non-empty);
/// 2. `./dist` in the current working directory (if it exists);
/// 3. Relative to the running server executable (`dist`, `../dist`, `../../dist`, `../../../dist`);
/// 4. Fallback `PathBuf::from("dist")`.
pub fn resolve_default_dist_dir() -> PathBuf {
    let env_dir = std::env::var_os(ENV_NOEXP_DIST_DIR);
    let exe_path = std::env::current_exe().ok();
    resolve_dist_dir_with(env_dir.as_deref(), exe_path.as_deref())
}

pub fn resolve_dist_dir_with(
    env_dist: Option<&std::ffi::OsStr>,
    exe_path: Option<&Path>,
) -> PathBuf {
    if let Some(raw) = env_dist {
        let p = PathBuf::from(raw);
        if !p.as_os_str().is_empty() {
            return p;
        }
    }

    let cwd_dist = PathBuf::from("dist");
    if cwd_dist.is_dir() {
        return cwd_dist;
    }

    if let Some(exe_dir) = exe_path.and_then(Path::parent) {
        let mut cursor = Some(exe_dir);
        for _ in 0..4 {
            if let Some(dir) = cursor {
                let candidate = dir.join("dist");
                if candidate.is_dir() {
                    return candidate;
                }
                let resources_candidate = dir.join("Resources").join("dist");
                if resources_candidate.is_dir() {
                    return resources_candidate;
                }
                cursor = dir.parent();
            } else {
                break;
            }
        }
    }

    cwd_dist
}

/// Configuration for the local loopback HTTP shell.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub db_path: PathBuf,
    pub dist_dir: PathBuf,
    pub port: u16,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            db_path: InstanceLock::default_db_path(),
            dist_dir: resolve_default_dist_dir(),
            port: DEFAULT_SERVER_PORT,
        }
    }
}

/// Running local HTTP shell handle. Dropping or calling `shutdown()` stops the server
/// and releases the exclusive `InstanceLock`.
pub struct StartedServer {
    addr: SocketAddr,
    bootstrap_token: String,
    access_code: String,
    shutdown_tx: watch::Sender<bool>,
    join_handle: Option<JoinHandle<AppResult<()>>>,
    scheduler: Option<SchedulerHandle>,
    _instance_lock: Option<InstanceLock>,
}

impl StartedServer {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn bootstrap_token(&self) -> &str {
        &self.bootstrap_token
    }

    /// Session-scoped manual unlock code printed in the terminal for standalone Web auth.
    pub fn access_code(&self) -> &str {
        &self.access_code
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.addr.port())
    }

    /// Launch URL carrying the single-use bootstrap token in the URL fragment so
    /// it is never sent in HTTP `Referer` headers or server access logs.
    pub fn bootstrap_url(&self) -> String {
        format!(
            "http://127.0.0.1:{}/#token={}",
            self.addr.port(),
            self.bootstrap_token
        )
    }

    pub async fn shutdown(mut self) -> AppResult<()> {
        self.shutdown_tx.send_replace(true);
        if let Some(scheduler) = self.scheduler.take() {
            scheduler.shutdown().await;
        }
        let outcome = match self.join_handle.take() {
            Some(handle) => handle
                .await
                .map_err(|err| AppError::Internal(format!("HTTP shell task join failed: {err}")))?,
            None => Ok(()),
        };
        self._instance_lock = None;
        outcome
    }
}

impl Drop for StartedServer {
    fn drop(&mut self) {
        self.shutdown_tx.send_replace(true);
    }
}

pub fn init_context(db_path: impl AsRef<Path>) -> AppResult<AppContext> {
    AppContext::open(db_path)
}

/// Acquires the single-instance lock for `config.db_path`, opens `AppContext`,
/// binds strictly to loopback (`127.0.0.1:<port>`), and starts serving.
pub async fn start_server(config: ServerConfig) -> AppResult<StartedServer> {
    if let Some(parent) = config.db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Err(err) = init_logging(parent) {
            tracing::warn!(
                code = %err.code(),
                detail = %err.detail(),
                "Failed to initialize file logging in HTTP shell"
            );
        }
    }
    let instance_lock = InstanceLock::acquire_for_db(&config.db_path)?;
    if config.db_path.file_name().and_then(|s| s.to_str()) == Some(DEFAULT_DB_FILE_NAME) {
        if let Some(parent) = config.db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _migrated = InstanceLock::migrate_default_legacy_data_if_needed(parent)?;
        }
    }
    let ctx = AppContext::open(&config.db_path)?;
    start_server_with_context(ctx, config.dist_dir, config.port, Some(instance_lock)).await
}

/// Starts the HTTP shell with an externally constructed `AppContext` (used by tests).
pub async fn start_server_with_context(
    ctx: AppContext,
    dist_dir: PathBuf,
    port: u16,
    instance_lock: Option<InstanceLock>,
) -> AppResult<StartedServer> {
    let bind_addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = TcpListener::bind(bind_addr).await.map_err(|err| {
        AppError::Internal(format!(
            "Failed to bind noexp HTTP shell on {bind_addr}: {err}"
        ))
    })?;
    let actual_addr = listener
        .local_addr()
        .map_err(|err| AppError::Internal(format!("Failed to read bound address: {err}")))?;

    let (auth, bootstrap_token) = AuthManager::new();
    let access_code = auth.access_code().to_string();
    let policy = HostOriginPolicy::for_loopback_port(actual_addr.port());
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let scheduler = ctx.start_scheduler(Duration::from_secs(DEFAULT_SCHEDULER_POLL_SECS));
    let state = ServerState {
        ctx,
        auth,
        dist_dir,
        shutdown_rx: shutdown_rx.clone(),
    };
    let router = build_router(state, policy);

    let join_handle = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                while !*shutdown_rx.borrow() {
                    if shutdown_rx.changed().await.is_err() {
                        break;
                    }
                }
            })
            .await
            .map_err(|err| AppError::Internal(format!("HTTP shell serve error: {err}")))
    });

    Ok(StartedServer {
        addr: actual_addr,
        bootstrap_token,
        access_code,
        shutdown_tx,
        join_handle: Some(join_handle),
        scheduler: Some(scheduler),
        _instance_lock: instance_lock,
    })
}

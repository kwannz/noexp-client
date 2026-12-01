pub mod auth;
pub mod middleware;
pub mod preview;
pub mod routes;
pub mod routes_monitor;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use app::{
    init_logging, AppContext, InstanceLock, SchedulerHandle, SecretBackendMode,
    DEFAULT_DB_FILE_NAME, DEFAULT_SCHEDULER_POLL_SECS,
};
use kernel::{AppError, AppResult};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::auth::AuthManager;
use crate::middleware::{detect_local_lan_ipv4s, HostOriginPolicy};
use crate::routes::{build_router, ServerState};

pub const DEFAULT_SERVER_PORT: u16 = 1421;
pub const ENV_NOEXP_DIST_DIR: &str = "NOEXP_DIST_DIR";
pub const ENV_NOEXP_BIND_ADDR: &str = "NOEXP_BIND_ADDR";
pub const ENV_NOEXP_ALLOW_LAN: &str = "NOEXP_ALLOW_LAN";
pub const ENV_NOEXP_ALLOWED_HOSTS: &str = "NOEXP_ALLOWED_HOSTS";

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

/// Configuration for the HTTP shell (defaults to strict loopback `127.0.0.1`; supports
/// explicit LAN dual-mode via `--lan` / `NOEXP_BIND_ADDR=0.0.0.0` / `NOEXP_ALLOW_LAN=1`).
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub db_path: PathBuf,
    pub dist_dir: PathBuf,
    pub port: u16,
    pub bind_addr: IpAddr,
    pub allow_lan: bool,
    pub allowed_hosts: Vec<String>,
    pub secret_backend: SecretBackendMode,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            db_path: InstanceLock::default_db_path(),
            dist_dir: resolve_default_dist_dir(),
            port: DEFAULT_SERVER_PORT,
            bind_addr: IpAddr::V4(Ipv4Addr::LOCALHOST),
            allow_lan: false,
            allowed_hosts: Vec::new(),
            secret_backend: SecretBackendMode::File,
        }
    }
}

impl ServerConfig {
    /// Applies `NOEXP_BIND_ADDR`, `NOEXP_ALLOW_LAN`, and `NOEXP_ALLOWED_HOSTS` environment overrides.
    /// Keeps `secret_backend = SecretBackendMode::File` so library/test callers never touch OS keychain.
    pub fn from_env() -> Result<Self, String> {
        let mut cfg = Self::default();
        if let Ok(raw_lan) = std::env::var(ENV_NOEXP_ALLOW_LAN) {
            let low = raw_lan.trim().to_ascii_lowercase();
            if matches!(low.as_str(), "1" | "true" | "yes" | "on") {
                cfg.allow_lan = true;
                cfg.bind_addr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
            }
        }
        if let Ok(raw_bind) = std::env::var(ENV_NOEXP_BIND_ADDR) {
            let trimmed = raw_bind.trim();
            if !trimmed.is_empty() {
                let ip: IpAddr = trimmed
                    .parse()
                    .map_err(|_| format!("Invalid {ENV_NOEXP_BIND_ADDR} value '{trimmed}'"))?;
                cfg.bind_addr = ip;
                if ip.is_unspecified() || !ip.is_loopback() {
                    cfg.allow_lan = true;
                }
            }
        }
        if let Ok(raw_hosts) = std::env::var(ENV_NOEXP_ALLOWED_HOSTS) {
            for host in raw_hosts.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                cfg.allowed_hosts.push(host.to_string());
            }
        }
        Ok(cfg)
    }

    /// Production `server` binary entrypoint configuration: selects OS keychain unless
    /// `NOEXP_SECRET_BACKEND=file` or `NOEXP_TEST_MODE=1` is explicitly configured.
    pub fn from_entrypoint_env() -> Result<Self, String> {
        let mut cfg = Self::from_env()?;
        cfg.secret_backend =
            SecretBackendMode::from_entrypoint_env().map_err(|err| err.to_string())?;
        Ok(cfg)
    }

    pub fn enable_lan(mut self) -> Self {
        self.allow_lan = true;
        self.bind_addr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);
        self
    }

    pub fn effective_bind_ip(&self) -> IpAddr {
        if self.allow_lan && self.bind_addr.is_loopback() {
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        } else {
            self.bind_addr
        }
    }
}

/// Running HTTP shell handle. Dropping or calling `shutdown()` stops the server
/// and releases the exclusive `InstanceLock`.
pub struct StartedServer {
    addr: SocketAddr,
    bootstrap_token: String,
    access_code: String,
    reporter_token: String,
    lan_enabled: bool,
    lan_urls: Vec<String>,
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

    /// Per-process random secret token for `X-Noexp-Reporter-Token` ingest auth.
    pub fn reporter_token(&self) -> &str {
        &self.reporter_token
    }

    pub fn lan_enabled(&self) -> bool {
        self.lan_enabled
    }

    pub fn lan_urls(&self) -> &[String] {
        &self.lan_urls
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

/// Acquires the single-instance lock for `config.db_path`, opens `AppContext`,
/// binds to `config.effective_bind_ip():<port>` (loopback by default, `0.0.0.0` in LAN mode),
/// and starts serving.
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
    let ctx = AppContext::open_with_secret_mode(&config.db_path, config.secret_backend)?;
    start_server_with_context_and_config(ctx, config, Some(instance_lock)).await
}

/// Starts the HTTP shell in loopback-only mode with an externally constructed `AppContext`.
// integration-test-hook: crates/server/tests/*
pub async fn start_server_with_context(
    ctx: AppContext,
    dist_dir: PathBuf,
    port: u16,
    instance_lock: Option<InstanceLock>,
) -> AppResult<StartedServer> {
    let config = ServerConfig {
        dist_dir,
        port,
        ..ServerConfig::default()
    };
    start_server_with_context_and_config(ctx, config, instance_lock).await
}

/// Starts the HTTP shell with an externally constructed `AppContext` and full `ServerConfig`
/// (supporting both loopback-only and Local+LAN dual-mode).
pub async fn start_server_with_context_and_config(
    ctx: AppContext,
    config: ServerConfig,
    instance_lock: Option<InstanceLock>,
) -> AppResult<StartedServer> {
    let (auth, bootstrap_token) =
        AuthManager::with_reporter_token(app::process_reporter_token());
    start_server_with_auth(ctx, config, auth, bootstrap_token, instance_lock).await
}

/// Starts the HTTP shell with a caller-supplied `AuthManager` (used for custom reporter token
/// synchronization and deterministic rate-limit/TTL tests).
pub async fn start_server_with_auth(
    ctx: AppContext,
    config: ServerConfig,
    mut auth: AuthManager,
    bootstrap_token: String,
    instance_lock: Option<InstanceLock>,
) -> AppResult<StartedServer> {
    if ctx.runner.computer_driver().is_some() {
        return Err(AppError::InvalidInput(
            "The HTTP server requires an application context without native computer control".to_string(),
        ));
    }
    let bind_ip = config.effective_bind_ip();
    let bind_addr = SocketAddr::new(bind_ip, config.port);
    let listener = TcpListener::bind(bind_addr).await.map_err(|err| {
        AppError::Internal(format!(
            "Failed to bind noexp HTTP shell on {bind_addr}: {err}"
        ))
    })?;
    let actual_addr = listener
        .local_addr()
        .map_err(|err| AppError::Internal(format!("Failed to read bound address: {err}")))?;
    let actual_port = actual_addr.port();
    auth.cookie_name = format!("{}_{actual_port}", auth::SESSION_COOKIE_PREFIX);

    let lan_enabled = config.allow_lan || !bind_ip.is_loopback();
    let mut extra_hosts = config.allowed_hosts.clone();
    let mut lan_urls = Vec::new();
    if lan_enabled {
        let mut discovered_ips = detect_local_lan_ipv4s();
        if !bind_ip.is_loopback() && !bind_ip.is_unspecified() {
            let explicit = bind_ip.to_string();
            if !discovered_ips.iter().any(|ip| ip == &explicit) {
                discovered_ips.insert(0, explicit);
            }
        }
        for ip in &discovered_ips {
            if !extra_hosts.iter().any(|h| h == ip) {
                extra_hosts.push(ip.clone());
            }
            lan_urls.push(format!("http://{ip}:{actual_port}"));
        }
    }

    let access_code = auth.access_code().to_string();
    let reporter_token = auth.reporter_token().to_string();
    let policy = HostOriginPolicy::for_port_with_hosts(actual_port, &extra_hosts, lan_enabled);
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let scheduler = ctx.start_scheduler(Duration::from_secs(DEFAULT_SCHEDULER_POLL_SECS));
    let state = ServerState {
        ctx,
        auth,
        dist_dir: config.dist_dir,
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
        reporter_token,
        lan_enabled,
        lan_urls,
        shutdown_tx,
        join_handle: Some(join_handle),
        scheduler: Some(scheduler),
        _instance_lock: instance_lock,
    })
}

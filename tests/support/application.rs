use app::AppContext;
use drivers::{EgoLiteConfig, EgoLiteDriver, SystemSshExecutor};
use kernel::{BrowserDriver, GatewayTransport, GlobalConfig};
use net::HttpModelClient;
use std::{net::SocketAddr, path::Path, sync::Arc};
use store::{SecretBackendMode, SqliteStore};

/// Ports a test supplies itself; every port left `None` gets the isolated default.
#[derive(Default)]
pub struct Ports {
    /// Default: a temporary SQLite file with the file credential backend.
    pub store: Option<Arc<SqliteStore>>,
    /// Default: an isolated ego-lite driver.
    pub browser: Option<Arc<dyn BrowserDriver>>,
}

pub fn open_with(dir: &Path, address: SocketAddr, ports: Ports) -> AppContext {
    std::fs::create_dir_all(dir).expect("isolated application directory");
    let store = ports.store.unwrap_or_else(|| {
        Arc::new(
            SqliteStore::open_with_secret_mode(dir.join("app.db"), SecretBackendMode::File)
                .expect("temporary SQLite"),
        )
    });
    let browser = ports
        .browser
        .unwrap_or_else(|| Arc::new(EgoLiteDriver::new(EgoLiteConfig::test_isolated())));
    std::fs::write(
        dir.join("ssh_config"),
        "Host *\n  HostName 127.0.0.1\n  Port 1\n  BatchMode yes\n",
    )
    .expect("isolated SSH configuration");
    AppContext::with_ports_and_dirs(
        store,
        HttpModelClient::for_loopback(address).expect("loopback gateway"),
        browser,
        Arc::new(SystemSshExecutor::new(
            "ssh",
            1,
            dir.join("ssh-sockets"),
            Some(dir.join("ssh_config")),
        )),
        dir.join("palaces"),
        dir,
    )
    .expect("application")
}

pub fn open(dir: &Path, address: SocketAddr) -> AppContext {
    open_with(dir, address, Ports::default())
}

/// Point a context at the loopback gateway over HTTP with `api_key`.
pub fn configure(ctx: AppContext, api_key: &str) -> AppContext {
    ctx.save_config(&GlobalConfig {
        gateway_transport: GatewayTransport::Http,
        api_key: api_key.into(),
        ..GlobalConfig::default()
    })
    .expect("save NOEXP configuration");
    ctx
}

pub fn context(dir: &Path, address: SocketAddr, api_key: &str) -> AppContext {
    configure(open(dir, address), api_key)
}

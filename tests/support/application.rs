use std::{net::SocketAddr, path::Path, sync::Arc};
use app::AppContext;
use drivers::{EgoLiteConfig, EgoLiteDriver, SystemSshExecutor};
use kernel::{GatewayTransport, GlobalConfig};
use net::HttpModelClient;
use store::{SecretBackendMode, SqliteStore};

pub fn open(dir: &Path, address: SocketAddr) -> AppContext {
    let store = SqliteStore::open_with_secret_mode(dir.join("app.db"), SecretBackendMode::File)
        .expect("temporary SQLite");
    std::fs::write(dir.join("ssh_config"), "Host *\n  HostName 127.0.0.1\n  Port 1\n  BatchMode yes\n").expect("isolated SSH configuration");
    AppContext::with_ports_and_dirs(
        Arc::new(store),
        Arc::new(HttpModelClient::for_loopback(address).expect("loopback gateway")),
        Arc::new(EgoLiteDriver::new(EgoLiteConfig::test_isolated())),
        Arc::new(SystemSshExecutor::new("ssh", 1, dir.join("ssh-sockets"), Some(dir.join("ssh_config")))),
        dir.join("palaces"), dir,
    ).expect("application")
}

pub fn context(dir: &Path, address: SocketAddr, api_key: &str) -> AppContext {
    let ctx = open(dir, address);
    ctx.save_config(&GlobalConfig {
        gateway_transport: GatewayTransport::Http, api_key: api_key.into(),
        ..GlobalConfig::default()
    }).expect("save NOEXP configuration");
    ctx
}

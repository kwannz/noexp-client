//! The isolated NOEXP store core tests run against: a temporary SQLite file with the file
//! credential backend, configured for the loopback HTTP gateway.
use kernel::{GatewayTransport, GlobalConfig};
use std::{path::Path, sync::Arc};
use store::{SecretBackendMode, SqliteStore};

pub fn noexp_config() -> GlobalConfig {
    GlobalConfig {
        gateway_transport: GatewayTransport::Http,
        api_key: "local-fixture-only".to_string(),
        ..GlobalConfig::default()
    }
}

/// Open `dir/app.db` and save `config` into it.
pub fn isolated_store(dir: &Path, config: &GlobalConfig) -> Arc<SqliteStore> {
    let store = SqliteStore::open_with_secret_mode(dir.join("app.db"), SecretBackendMode::File)
        .expect("isolated SQLite");
    store.save_config(config).expect("save NOEXP configuration");
    Arc::new(store)
}

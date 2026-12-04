//! 职责：`crates/app` 集成测试用例模块 `palace_key_file`，验证对应产品契约与边界行为。
//! 边界与依赖：由 `tests/integration.rs` 挂载，仅使用独立临时目录与环回测试夹具。
//! 核心不变量/约束：禁止修改进程全局环境变量、当前工作目录或真实系统钥匙串。

//! PALACE-KEY-01 / ADR-017: the one approved exception to "one keychain entry holds all keys".
//!
//! A memory palace's external (Qdrant) API key is stored as its own `0600` file,
//! `.noexp_palace_<id>.secret`, in the app data directory next to `palaces/`, never in the
//! single secret store and never in SQLite. This drives the real router the composition root
//! wires (`RoutedMemoryStore::open(store, data_dir/palaces, data_dir)`) and checks both sides
//! of the boundary. The OS keychain behind the single secret store is replaced by a counting
//! provider only because tests may never touch the user's real keychain.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use app::memory_router::RoutedMemoryStore;
use kernel::{MemoryBackendKind, PalaceConfig};
use store::{KeyringProvider, KeyringSecretStore, SqliteStore};
use tempfile::tempdir;

#[derive(Default)]
struct CountingKeyringProvider {
    entries: Mutex<HashMap<(String, String), String>>,
    calls: AtomicUsize,
}

impl KeyringProvider for CountingKeyringProvider {
    fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(self
            .entries
            .lock()
            .expect("lock")
            .get(&(service.into(), account.into()))
            .cloned())
    }

    fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.entries
            .lock()
            .expect("lock")
            .insert((service.into(), account.into()), secret.into());
        Ok(())
    }

    fn delete_password(&self, service: &str, account: &str) -> Result<(), String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.entries
            .lock()
            .expect("lock")
            .remove(&(service.to_string(), account.to_string()));
        Ok(())
    }
}

fn all_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            all_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn creating_a_qdrant_palace_writes_a_0600_key_file_and_nothing_into_the_single_secret_store() {
    const PALACE_KEY: &str = "qdr-palace-key-01-boundary";
    const GATEWAY_KEY: &str = "gateway-key-palace-key-01";
    let data_dir = tempdir().expect("tempdir");
    let provider = Arc::new(CountingKeyringProvider::default());
    let secrets = Arc::new(KeyringSecretStore::with_provider(
        "ai.noexp.workspace",
        "gateway_api_key",
        data_dir.path().join(".noexp_secret"),
        Arc::clone(&provider) as Arc<dyn KeyringProvider>,
    ));
    secrets
        .set_api_key(GATEWAY_KEY)
        .expect("store the gateway key in the single entry");
    let store = Arc::new(
        SqliteStore::open_with_secret_backend(
            data_dir.path().join("noexp.db"),
            Arc::clone(&secrets),
        )
        .expect("open store"),
    );
    let router = RoutedMemoryStore::open(
        Arc::clone(&store),
        data_dir.path().join("palaces"),
        data_dir.path(),
    )
    .expect("open router");
    let calls_before = provider.calls.load(Ordering::SeqCst);

    let saved = router
        .save_palace(&PalaceConfig {
            id: "palace-key-01".into(),
            name: "Boundary palace".into(),
            backend: MemoryBackendKind::Qdrant,
            external_url: Some("http://127.0.0.1:9".into()),
            external_api_key: Some(PALACE_KEY.into()),
            has_external_api_key: false,
            chunk_size: 800,
            chunk_overlap: 120,
            updated_at: String::new(),
        })
        .expect("save palace");
    assert!(
        saved.has_external_api_key,
        "the saved palace reports its stored key"
    );
    assert_eq!(
        saved.external_api_key, None,
        "the key is never handed back to the shell"
    );

    // The palace key lives in its own 0600 file in the data directory.
    let key_file = data_dir.path().join(".noexp_palace_palace-key-01.secret");
    let contents = std::fs::read_to_string(&key_file).expect("palace key file exists");
    assert!(
        contents.contains(PALACE_KEY),
        "the key file holds the palace key"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&key_file)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o777,
            0o600,
            "palace key file must be owner read/write only"
        );
    }

    // The single secret store was not touched and still holds only the gateway key.
    assert_eq!(
        provider.calls.load(Ordering::SeqCst),
        calls_before,
        "saving a palace key must not reach the single keychain entry"
    );
    let entries = provider.entries.lock().expect("lock").clone();
    assert_eq!(
        entries.len(),
        1,
        "the keychain holds exactly one entry: {:?}",
        entries.keys()
    );
    let document: serde_json::Value =
        serde_json::from_str(entries.values().next().expect("the entry")).expect("slot document");
    assert_eq!(document["v"], 1);
    let gateways = document["gateways"].as_object().expect("gateways object");
    assert_eq!(gateways.len(), 1);
    let slot = gateways[kernel::GATEWAY_ORIGIN]
        .as_object()
        .expect("gateway slot object");
    assert_eq!(
        slot.len(),
        4,
        "no palace key fields in gateway slot: {slot:?}"
    );
    assert_eq!(slot["api_key"], GATEWAY_KEY);
    assert_eq!(slot["key_source"], "manual");
    assert_eq!(slot["generation"], 1);
    assert!(slot["updated_at_ms"].as_i64().unwrap() > 0);

    // No other file in the data directory (SQLite, WAL, shared fallback, palace DBs) holds the key.
    let mut files = Vec::new();
    all_files(data_dir.path(), &mut files);
    for file in files.iter().filter(|f| **f != key_file) {
        let bytes = std::fs::read(file).expect("read file");
        assert!(
            !bytes
                .windows(PALACE_KEY.len())
                .any(|w| w == PALACE_KEY.as_bytes()),
            "palace key leaked into {}",
            file.display()
        );
    }

    // Deleting the palace removes its key file, again without touching the keychain.
    assert!(router
        .delete_palace("palace-key-01")
        .expect("delete palace"));
    assert!(
        !key_file.exists(),
        "deleting the palace removes its key file"
    );
    assert_eq!(provider.calls.load(Ordering::SeqCst), calls_before);
}

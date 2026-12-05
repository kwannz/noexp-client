//! 职责：验证 PALACE-KEY-01 / STO-NO-KEYCHAIN-01 的宫殿密钥文件与主凭据文档隔离。
//! 边界与依赖：驱动真实 RoutedMemoryStore、SecretStore 与临时 SQLite，不使用存储替身。
//! 核心不变量：宫殿密钥仅进入独立 0600 原始文件，创建和删除均不修改主凭据文件。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use app::memory_router::RoutedMemoryStore;
use kernel::{MemoryBackendKind, PalaceConfig};
use store::{SecretBackendMode, SecretStore, SqliteStore};
use tempfile::tempdir;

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
    let db_path = data_dir.path().join("noexp.db");
    let secrets = Arc::new(
        SecretStore::for_db_path_with_mode(&db_path, SecretBackendMode::File)
            .expect("open file secret store"),
    );
    secrets
        .set_api_key(GATEWAY_KEY)
        .expect("store the gateway key in the main credential file");
    let store = Arc::new(
        SqliteStore::open_with_secret_backend(db_path, Arc::clone(&secrets)).expect("open store"),
    );
    let router = RoutedMemoryStore::open(
        Arc::clone(&store),
        data_dir.path().join("palaces"),
        data_dir.path(),
    )
    .expect("open router");
    let main_secret_before = std::fs::read(secrets.secret_path()).expect("main credential file");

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
    assert_eq!(contents, PALACE_KEY, "the palace file keeps the raw format");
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

    // The actual main document remains byte-for-byte unchanged and contains only the gateway key.
    assert_eq!(
        std::fs::read(secrets.secret_path()).expect("main credential file"),
        main_secret_before,
        "saving a palace key must not rewrite the main credential document"
    );
    let document: serde_json::Value =
        serde_json::from_slice(&main_secret_before).expect("slot document");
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

    // No other file in the data directory, including SQLite, WAL and the main document, holds the key.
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

    // Deleting the palace removes its key file and preserves the main credential document.
    assert!(router
        .delete_palace("palace-key-01")
        .expect("delete palace"));
    assert!(
        !key_file.exists(),
        "deleting the palace removes its key file"
    );
    assert_eq!(
        std::fs::read(secrets.secret_path()).expect("main credential file after palace deletion"),
        main_secret_before
    );
    assert_eq!(
        secrets
            .get_api_key()
            .expect("read the real main credential file")
            .as_deref(),
        Some(GATEWAY_KEY)
    );
}

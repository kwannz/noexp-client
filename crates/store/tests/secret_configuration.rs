//! 职责：通过独立测试进程验证密钥后端环境配置与真实 SQLite/文件边界。
//! 边界与依赖：调用公开 SecretStore/SqliteStore，所有数据均在独立临时目录。
//! 核心不变量：默认仅用本地文件；无效配置先拒绝，测试内存不落盘，密钥不进入 SQLite。

use std::process::Command;
use store::{SecretBackendMode, SecretStore, SqliteStore};

fn run_child(mode: &str, backend: Option<&str>, test_mode: bool) {
    let mut child = Command::new(std::env::current_exe().unwrap());
    child
        .args(["--exact", "secret_configuration_child", "--nocapture"])
        .env("NOEXP_SECRET_CONFIGURATION_CHILD", mode)
        .env_remove("NOEXP_SECRET_BACKEND")
        .env_remove("NOEXP_TEST_MODE");
    if let Some(backend) = backend {
        child.env("NOEXP_SECRET_BACKEND", backend);
    }
    if test_mode {
        child.env("NOEXP_TEST_MODE", "1");
    }
    let output = child.output().unwrap();
    assert!(
        output.status.success(),
        "case {mode}/{backend:?}:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn unsupported_secret_backends_are_rejected_before_opening_storage() {
    for backend in ["invalid", "os", "keychain"] {
        run_child("invalid", Some(backend), false);
        run_child("invalid", Some(backend), true);
    }
}

#[test]
fn file_configuration_persists_credentials_outside_sqlite() {
    run_child("file", Some("file"), false);
}

#[test]
fn plain_cargo_test_without_env_vars_uses_local_secret_files() {
    run_child("file", None, false);
}

#[test]
fn memory_backend_requires_test_mode_and_does_not_persist_credentials() {
    run_child("invalid", Some("memory"), false);
    run_child("memory", Some("memory"), true);
}

#[test]
fn separate_instances_read_current_disk_state_and_never_reuse_a_deleted_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.db");
    let first = SecretStore::for_db_path_with_mode(&path, SecretBackendMode::File).unwrap();
    let second = SecretStore::for_db_path_with_mode(&path, SecretBackendMode::File).unwrap();
    first.set_api_key("first-value").unwrap();
    assert_eq!(
        second.get_api_key().unwrap().as_deref(),
        Some("first-value")
    );
    first.set_api_key("updated-value").unwrap();
    assert_eq!(
        second.get_api_key().unwrap().as_deref(),
        Some("updated-value")
    );
    first.delete_api_key().unwrap();
    assert_eq!(second.get_api_key().unwrap(), None);
    assert_eq!(second.get_cached_api_key(), None);
}

#[test]
fn secret_configuration_child() {
    let Ok(mode) = std::env::var("NOEXP_SECRET_CONFIGURATION_CHILD") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    let db_path = data_dir.join("test.db");
    if mode == "invalid" {
        let error = SecretBackendMode::from_entrypoint_env().unwrap_err();
        assert_eq!(error.class(), kernel::ErrorClass::UserFixable);
        assert!(SqliteStore::open(&db_path).is_err());
        assert!(!data_dir.exists());
        return;
    }
    if mode == "memory" {
        assert_eq!(
            SecretBackendMode::from_entrypoint_env().unwrap(),
            SecretBackendMode::Memory
        );
        let backend = SecretStore::for_db_path(&db_path).unwrap();
        backend.set_api_key("memory-only").unwrap();
        assert_eq!(
            backend.get_api_key().unwrap().as_deref(),
            Some("memory-only")
        );
        let reopened = SecretStore::for_db_path(&db_path).unwrap();
        assert_eq!(reopened.get_api_key().unwrap(), None);
        assert!(!data_dir.exists());
        return;
    }
    assert_eq!(mode, "file");
    assert_eq!(
        SecretBackendMode::from_entrypoint_env().unwrap(),
        SecretBackendMode::File
    );
    let store = SqliteStore::open(&db_path).unwrap();
    let mut config = store.get_config().unwrap();
    assert!(!config.has_api_key);
    assert!(!config.keychain_degraded);
    config.api_key = "temporary-credential".into();
    store.save_config(&config).unwrap();
    drop(store);
    let reopened = SqliteStore::open(&db_path).unwrap();
    assert_eq!(reopened.get_config().unwrap().api_key, config.api_key);
    let db = rusqlite::Connection::open(&db_path).unwrap();
    let persisted: String = db
        .query_row(
            "SELECT api_key FROM global_config WHERE id = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(persisted.is_empty());
    let backend = SecretStore::for_db_path(&db_path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(backend.secret_path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    backend.delete_api_key().unwrap();
    assert!(!reopened.get_config().unwrap().has_api_key);
}

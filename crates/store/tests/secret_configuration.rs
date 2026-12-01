use std::process::{Command, Output};

use store::SqliteStore;

#[test]
fn unknown_secret_backend_is_rejected_before_opening_storage() {
    let output = run_child("invalid", "invalid");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

fn run_child(mode: &str, backend: &str) -> Output {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "secret_configuration_child", "--nocapture"])
        .env("NOEXP_SECRET_CONFIGURATION_CHILD", mode)
        .env("NOEXP_SECRET_BACKEND", backend)
        .env("NOEXP_TEST_MODE", "1")
        .output()
        .unwrap()
}

#[test]
fn file_configuration_persists_credentials_outside_sqlite() {
    let output = run_child("file", "file");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn test_configuration_panics_before_every_os_keychain_operation() {
    for operation in ["os-read", "os-write", "os-delete"] {
        let output = run_child(operation, "os");
        assert!(!output.status.success(), "{operation} must panic");
        assert!(String::from_utf8_lossy(&output.stderr).contains(
            "STO-016 run=none conversation=none: test configuration reached the OS keychain"
        ));
    }
}

#[test]
fn secret_configuration_child() {
    let Ok(mode) = std::env::var("NOEXP_SECRET_CONFIGURATION_CHILD") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("test.db");
    if mode == "invalid" {
        assert!(
            SqliteStore::open(&db_path).is_err(),
            "unknown secret backend must be rejected"
        );
        return;
    }
    use store::{KeyringSecretStore, SecretBackend};
    let backend = KeyringSecretStore::for_db_path(&db_path).unwrap();
    match mode.as_str() {
        "os-read" => {
            backend.get_api_key().unwrap();
        }
        "os-write" => {
            backend.set_api_key("test-only").unwrap();
        }
        "os-delete" => {
            backend.delete_api_key().unwrap();
        }
        "file" => {
            let store = SqliteStore::open(&db_path).unwrap();
            let mut config = store.get_config().unwrap();
            assert!(!config.has_api_key);
            assert!(config.keychain_degraded);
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
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    std::fs::metadata(backend.fallback_path())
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
        other => panic!("unknown test case: {other}"),
    }
}

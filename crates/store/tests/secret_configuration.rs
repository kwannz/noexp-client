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
fn plain_cargo_test_without_env_vars_never_selects_os_keychain() {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "secret_configuration_child", "--nocapture"])
        .env("NOEXP_SECRET_CONFIGURATION_CHILD", "plain-default")
        .env_remove("NOEXP_TEST_MODE")
        .env_remove("NOEXP_SECRET_BACKEND")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "plain default must use file backend and never touch OS keychain.\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn keyring_secret_store_caches_single_read_and_updates_on_write_and_delete() {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use store::{KeyringProvider, KeyringSecretStore, SecretBackend};

    #[derive(Default)]
    struct CountingKeyring {
        entries: Mutex<HashMap<(String, String), String>>,
        get_calls: AtomicUsize,
        reads_before_write: AtomicUsize,
    }

    impl CountingKeyring {
        fn stored(&self, service: &str, account: &str) -> Option<String> {
            self.entries
                .lock()
                .unwrap()
                .get(&(service.to_string(), account.to_string()))
                .cloned()
        }
    }

    impl KeyringProvider for CountingKeyring {
        fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, String> {
            self.get_calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.stored(service, account))
        }

        fn get_password_before_write(
            &self,
            service: &str,
            account: &str,
        ) -> Result<Option<String>, String> {
            self.reads_before_write.fetch_add(1, Ordering::SeqCst);
            Ok(self.stored(service, account))
        }

        fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), String> {
            self.entries.lock().unwrap().insert(
                (service.to_string(), account.to_string()),
                secret.to_string(),
            );
            Ok(())
        }

        fn delete_password(&self, service: &str, account: &str) -> Result<(), String> {
            self.entries
                .lock()
                .unwrap()
                .remove(&(service.to_string(), account.to_string()));
            Ok(())
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(CountingKeyring::default());
    provider
        .set_password(
            "ai.noexp.workspace",
            "gateway_api_key",
            &serde_json::json!({"v": 1, "gateways": {kernel::GATEWAY_ORIGIN: {"api_key": "sk-cached-1111"}}})
                .to_string(),
        )
        .unwrap();
    let backend = KeyringSecretStore::with_provider(
        "ai.noexp.workspace",
        "gateway_api_key",
        dir.path().join(".noexp_secret"),
        Arc::clone(&provider) as Arc<dyn KeyringProvider>,
    );

    // 5 consecutive reads must issue at most 1 provider read.
    for _ in 0..5 {
        assert_eq!(
            backend.get_api_key().unwrap().as_deref(),
            Some("sk-cached-1111")
        );
    }
    assert_eq!(
        provider.get_calls.load(Ordering::SeqCst),
        1,
        "KeyringSecretStore must read underlying provider at most once"
    );

    // Write reads the entry once right before replacing it (the other build may have saved
    // since) and updates the cache; subsequent reads must NOT hit provider again.
    backend.set_api_key("sk-updated-2222").unwrap();
    assert_eq!(
        backend.get_api_key().unwrap().as_deref(),
        Some("sk-updated-2222")
    );
    assert_eq!(provider.get_calls.load(Ordering::SeqCst), 1);
    assert_eq!(provider.reads_before_write.load(Ordering::SeqCst), 1);

    // Delete updates cache directly; subsequent reads must NOT hit provider again.
    backend.delete_api_key().unwrap();
    assert_eq!(backend.get_api_key().unwrap(), None);
    assert_eq!(provider.get_calls.load(Ordering::SeqCst), 1);
    assert_eq!(provider.reads_before_write.load(Ordering::SeqCst), 2);
}

#[test]
fn secret_configuration_child() {
    let Ok(mode) = std::env::var("NOEXP_SECRET_CONFIGURATION_CHILD") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("test.db");
    if mode == "plain-default" {
        let store = SqliteStore::open(&db_path).unwrap();
        let cfg = store.get_config().unwrap();
        assert!(
            cfg.keychain_degraded,
            "plain SqliteStore::open outside desktop/server entrypoint must default to local file backend, not OS keychain"
        );
        return;
    }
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

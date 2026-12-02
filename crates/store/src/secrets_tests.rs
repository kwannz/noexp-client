use std::collections::HashMap;
use tempfile::tempdir;

use super::*;

#[derive(Default)]
struct InMemoryProvider {
    entries: Mutex<HashMap<(String, String), String>>,
    get_calls: AtomicUsize,
}

impl KeyringProvider for InMemoryProvider {
    fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        self.get_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self
            .entries
            .lock()
            .unwrap()
            .get(&(service.to_string(), account.to_string()))
            .cloned())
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

#[test]
#[should_panic(expected = "STO-017")]
fn second_uncached_provider_read_panics_via_single_read_counter_guard() {
    let root = tempdir().expect("tempdir");
    let provider = Arc::new(InMemoryProvider::default());
    let provider_dyn: Arc<dyn KeyringProvider> = provider;
    let store = KeyringSecretStore::with_provider(
        KEYRING_SERVICE,
        DEFAULT_KEYRING_ACCOUNT,
        root.path().join(FALLBACK_SECRET_FILE_NAME),
        Arc::clone(&provider_dyn),
    );
    let _first = store
        .load_from_provider_once(&provider_dyn)
        .expect("first read");
    let _second = store.load_from_provider_once(&provider_dyn);
}

/// The other build's gateway origin: its slot shares the single entry with this build's.
fn other_origin() -> &'static str {
    if kernel::GATEWAY_IS_GRAY {
        kernel::OFFICIAL_GATEWAY_ORIGIN
    } else {
        "https://pro.noexp.net"
    }
}

/// A provider whose writes can be refused, to exercise the keychain-write-failure paths.
#[derive(Default)]
struct Keychain {
    inner: InMemoryProvider,
    refuse_writes: AtomicBool,
}

impl Keychain {
    fn holding(value: &str) -> Arc<Self> {
        let keychain = Arc::new(Self::default());
        keychain
            .inner
            .set_password(KEYRING_SERVICE, DEFAULT_KEYRING_ACCOUNT, value)
            .unwrap();
        keychain
    }

    /// Looks at the stored bytes without counting as a store read.
    fn value(&self) -> Option<String> {
        self.inner
            .entries
            .lock()
            .unwrap()
            .get(&(
                KEYRING_SERVICE.to_string(),
                DEFAULT_KEYRING_ACCOUNT.to_string(),
            ))
            .cloned()
    }

    fn document(&self) -> serde_json::Value {
        serde_json::from_str(&self.value().expect("entry exists")).expect("entry is JSON")
    }
}

impl KeyringProvider for Keychain {
    fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        self.inner.get_password(service, account)
    }

    fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), String> {
        if self.refuse_writes.load(Ordering::SeqCst) {
            return Err("keychain write refused".into());
        }
        self.inner.set_password(service, account, secret)
    }

    fn delete_password(&self, service: &str, account: &str) -> Result<(), String> {
        if self.refuse_writes.load(Ordering::SeqCst) {
            return Err("keychain write refused".into());
        }
        self.inner.delete_password(service, account)
    }
}

fn store_on(keychain: &Arc<Keychain>, dir: &Path) -> KeyringSecretStore {
    KeyringSecretStore::with_provider(
        KEYRING_SERVICE,
        DEFAULT_KEYRING_ACCOUNT,
        dir.join(FALLBACK_SECRET_FILE_NAME),
        Arc::clone(keychain) as Arc<dyn KeyringProvider>,
    )
}

#[test]
fn this_build_uses_only_its_own_slot_of_the_single_keychain_entry() {
    let root = tempdir().expect("tempdir");
    let other = other_origin();
    let keychain = Keychain::holding(
        &serde_json::json!({"v": 1, "gateways": {other: {"api_key": "sk-other-build"}}})
            .to_string(),
    );
    let store = store_on(&keychain, root.path());

    assert_eq!(
        store.get_api_key().unwrap(),
        None,
        "never the other build's key"
    );
    store.set_api_key("sk-this-build").unwrap();
    assert!(!store.is_degraded(), "a healthy keychain is not degraded");
    assert!(
        !root.path().join(FALLBACK_SECRET_FILE_NAME).exists(),
        "no secret file while the keychain works"
    );
    assert_eq!(
        keychain.document(),
        serde_json::json!({"v": 1, "gateways": {
            other: {"api_key": "sk-other-build"},
            kernel::GATEWAY_ORIGIN: {"api_key": "sk-this-build", "key_source": "manual"},
        }})
    );
    assert_eq!(
        keychain.inner.entries.lock().unwrap().len(),
        1,
        "still one keychain entry"
    );

    store.delete_api_key().unwrap();
    assert_eq!(store.get_api_key().unwrap(), None);
    assert_eq!(
        keychain.document(),
        serde_json::json!({"v": 1, "gateways": {other: {"api_key": "sk-other-build"}}}),
        "signing out of this build keeps the other build's key"
    );
    assert_eq!(keychain.inner.get_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_pre_slot_keychain_value_is_the_official_key_and_is_rewritten_once() {
    let root = tempdir().expect("tempdir");
    let keychain = Keychain::holding("sk-legacy-official");
    let store = store_on(&keychain, root.path());

    let expected = (!kernel::GATEWAY_IS_GRAY).then(|| "sk-legacy-official".to_string());
    assert_eq!(store.get_api_key().unwrap(), expected);
    assert_eq!(store.get_api_key().unwrap(), expected);
    assert_eq!(
        keychain.document(),
        serde_json::json!({"v": 1, "gateways": {
            kernel::OFFICIAL_GATEWAY_ORIGIN: {"api_key": "sk-legacy-official", "key_source": "manual"},
        }})
    );
    assert_eq!(keychain.inner.get_calls.load(Ordering::SeqCst), 1);
    assert!(!store.is_degraded());
}

#[test]
fn a_failed_rewrite_keeps_the_stored_bytes_and_reports_degraded() {
    let root = tempdir().expect("tempdir");
    let keychain = Keychain::holding("sk-legacy-official");
    keychain.refuse_writes.store(true, Ordering::SeqCst);
    let store = store_on(&keychain, root.path());

    let expected = (!kernel::GATEWAY_IS_GRAY).then(|| "sk-legacy-official".to_string());
    assert_eq!(store.get_api_key().unwrap(), expected);
    assert!(store.is_degraded());
    assert_eq!(keychain.value().as_deref(), Some("sk-legacy-official"));
    assert!(!root.path().join(FALLBACK_SECRET_FILE_NAME).exists());
}

#[test]
fn a_fallback_file_is_folded_into_this_builds_slot_when_the_keychain_works_again() {
    let root = tempdir().expect("tempdir");
    let other = other_origin();
    let keychain = Keychain::holding(
        &serde_json::json!({"v": 1, "gateways": {other: {"api_key": "sk-other-build"}}})
            .to_string(),
    );
    // A pre-slot fallback file lives in this build's own data directory, so it is this build's.
    let fallback = root.path().join(FALLBACK_SECRET_FILE_NAME);
    std::fs::write(&fallback, "sk-from-degraded-run").unwrap();
    let store = store_on(&keychain, root.path());

    assert_eq!(
        store.get_api_key().unwrap().as_deref(),
        Some("sk-from-degraded-run")
    );
    assert!(!fallback.exists(), "the file is removed once folded in");
    assert!(!store.is_degraded());
    assert_eq!(
        keychain.document(),
        serde_json::json!({"v": 1, "gateways": {
            other: {"api_key": "sk-other-build"},
            kernel::GATEWAY_ORIGIN: {"api_key": "sk-from-degraded-run", "key_source": "manual"},
        }}),
        "the other build's key is not overwritten"
    );
}

#[test]
fn a_keychain_write_failure_keeps_every_slot_in_the_0600_fallback_file() {
    let root = tempdir().expect("tempdir");
    let other = other_origin();
    let keychain = Keychain::holding(
        &serde_json::json!({"v": 1, "gateways": {other: {"api_key": "sk-other-build"}}})
            .to_string(),
    );
    keychain.refuse_writes.store(true, Ordering::SeqCst);
    let store = store_on(&keychain, root.path());
    store.set_api_key("sk-this-build").unwrap();
    assert!(store.is_degraded());
    let file: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.path().join(FALLBACK_SECRET_FILE_NAME)).unwrap(),
    )
    .unwrap();
    assert_eq!(file["gateways"][other]["api_key"], "sk-other-build");
    assert_eq!(
        file["gateways"][kernel::GATEWAY_ORIGIN]["api_key"],
        "sk-this-build"
    );
}

#[test]
fn a_newer_or_unreadable_entry_is_reported_and_never_overwritten() {
    for (stored, code) in [
        (r#"{"v":2,"gateways":{}}"#, "STO-025"),
        ("{broken", "STO-026"),
    ] {
        let root = tempdir().expect("tempdir");
        let keychain = Keychain::holding(stored);
        let store = store_on(&keychain, root.path());
        assert_eq!(store.get_api_key().unwrap_err().code(), code);
        assert_eq!(store.set_api_key("sk-new").unwrap_err().code(), code);
        assert_eq!(store.delete_api_key().unwrap_err().code(), code);
        assert_eq!(keychain.value().as_deref(), Some(stored));
        assert_eq!(keychain.inner.get_calls.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn the_explicit_file_backend_keeps_the_slot_document_and_palace_files_stay_raw() {
    let root = tempdir().expect("tempdir");
    let db = root.path().join("state.sqlite3");
    let store = KeyringSecretStore::for_db_path_with_mode(&db, SecretBackendMode::File).unwrap();
    store.set_api_key("sk-file-mode").unwrap();
    let file: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.path().join(FALLBACK_SECRET_FILE_NAME)).unwrap(),
    )
    .unwrap();
    assert_eq!(
        file["gateways"][kernel::GATEWAY_ORIGIN]["api_key"],
        "sk-file-mode"
    );
    assert_eq!(
        store.get_api_key().unwrap().as_deref(),
        Some("sk-file-mode")
    );

    // Palace key files (ADR-017) hold the key itself, even one that looks like a document.
    let palaces = crate::PalaceSecretStore::new(root.path());
    palaces.set_api_key("p", "{qdrant-key").unwrap();
    assert_eq!(
        palaces
            .get_api_key("p")
            .unwrap()
            .map(|k| k.expose().to_string())
            .as_deref(),
        Some("{qdrant-key")
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join(".noexp_palace_p.secret")).unwrap(),
        "{qdrant-key"
    );
}

#[test]
fn a_pre_slot_fallback_file_is_rewritten_as_a_document_on_first_read() {
    let root = tempdir().expect("tempdir");
    let db = root.path().join("state.sqlite3");
    let fallback = root.path().join(FALLBACK_SECRET_FILE_NAME);
    std::fs::write(&fallback, "sk-legacy-file").unwrap();
    let store = KeyringSecretStore::for_db_path_with_mode(&db, SecretBackendMode::File).unwrap();

    assert_eq!(
        store.get_api_key().unwrap().as_deref(),
        Some("sk-legacy-file")
    );
    let file: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&fallback).unwrap()).unwrap();
    assert_eq!(
        file,
        serde_json::json!({"v": 1, "gateways": {
            kernel::GATEWAY_ORIGIN: {"api_key": "sk-legacy-file", "key_source": "manual"},
        }})
    );
}

#[cfg(unix)]
#[test]
fn the_fallback_file_is_replaced_whole_never_written_through_a_link() {
    let root = tempdir().expect("tempdir");
    let db = root.path().join("state.sqlite3");
    let fallback = root.path().join(FALLBACK_SECRET_FILE_NAME);
    let elsewhere = root.path().join("elsewhere.txt");
    std::fs::write(&elsewhere, "not a secret").unwrap();
    std::os::unix::fs::symlink(&elsewhere, &fallback).unwrap();
    let store = KeyringSecretStore::for_db_path_with_mode(&db, SecretBackendMode::File).unwrap();

    store.set_api_key("sk-atomic").unwrap();
    assert_eq!(
        std::fs::read_to_string(&elsewhere).unwrap(),
        "not a secret",
        "the link target is untouched"
    );
    let meta = std::fs::symlink_metadata(&fallback).unwrap();
    assert!(meta.file_type().is_file(), "the link itself was replaced");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    let leftovers: Vec<_> = std::fs::read_dir(root.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn a_fallback_file_that_cannot_be_replaced_is_reported_as_a_write_failure() {
    let root = tempdir().expect("tempdir");
    let db = root.path().join("state.sqlite3");
    let fallback = root.path().join(FALLBACK_SECRET_FILE_NAME);
    let store = KeyringSecretStore::for_db_path_with_mode(&db, SecretBackendMode::File).unwrap();
    store.set_api_key("sk-first").unwrap();

    std::fs::remove_file(&fallback).unwrap();
    std::fs::create_dir(&fallback).unwrap();
    std::fs::write(fallback.join("keep"), "x").unwrap();
    let err = store.set_api_key("sk-second").unwrap_err();
    assert_eq!(err.code(), "STO-013", "{err}");
    match store.last_op() {
        SecretLastOp::Failed { op, error_code, .. } => {
            assert_eq!((op.as_str(), error_code.as_str()), ("write", "STO-013"));
        }
        other => panic!("{other:?}"),
    }
}

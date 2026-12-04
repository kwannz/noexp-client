use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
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
        .load_provider(&mut store.st(), provider_dyn.as_ref())
        .expect("first read");
    let _second = store.load_provider(&mut store.st(), provider_dyn.as_ref());
}

/// The other build's gateway origin: its slot shares the single entry with this build's.
fn other_origin() -> &'static str {
    if kernel::GATEWAY_IS_GRAY {
        kernel::OFFICIAL_GATEWAY_ORIGIN
    } else {
        "https://pro.noexp.net"
    }
}

/// A provider whose reads or writes can be refused, to exercise the keychain-failure paths.
#[derive(Default)]
struct Keychain {
    inner: InMemoryProvider,
    refuse_reads: AtomicBool,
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
        if self.refuse_reads.load(Ordering::SeqCst) {
            return Err("keychain read refused".into());
        }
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
    let doc = keychain.document();
    assert_eq!(doc["v"], 1);
    assert_eq!(
        doc["gateways"][other],
        serde_json::json!({"api_key": "sk-other-build"})
    );
    assert_eq!(
        doc["gateways"][kernel::GATEWAY_ORIGIN]["api_key"],
        "sk-this-build"
    );
    assert_eq!(
        doc["gateways"][kernel::GATEWAY_ORIGIN]["key_source"],
        "manual"
    );
    assert_eq!(doc["gateways"][kernel::GATEWAY_ORIGIN]["generation"], 1);
    assert!(
        doc["gateways"][kernel::GATEWAY_ORIGIN]["updated_at_ms"]
            .as_i64()
            .unwrap()
            > 0
    );
    assert_eq!(
        keychain.inner.entries.lock().unwrap().len(),
        1,
        "still one keychain entry"
    );

    store.delete_api_key().unwrap();
    assert_eq!(store.get_api_key().unwrap(), None);
    let after_del = keychain.document();
    assert_eq!(
        after_del["gateways"][other],
        serde_json::json!({"api_key": "sk-other-build"}),
        "signing out of this build keeps the other build's key"
    );
    assert!(after_del["gateways"][kernel::GATEWAY_ORIGIN]
        .get("api_key")
        .is_none());
    assert_eq!(
        after_del["gateways"][kernel::GATEWAY_ORIGIN]["generation"],
        2
    );
    assert_eq!(
        keychain.inner.get_calls.load(Ordering::SeqCst),
        3,
        "one load, then one read right before each of the two writes"
    );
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
fn a_keychain_write_failure_puts_only_this_builds_slot_in_the_0600_fallback_file() {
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
    assert_eq!(file["v"], 1);
    assert_eq!(
        file["gateways"].as_object().unwrap().len(),
        1,
        "the other build's key is never copied into this build's data directory"
    );
    assert_eq!(
        file["gateways"][kernel::GATEWAY_ORIGIN]["api_key"],
        "sk-this-build"
    );
    assert_eq!(
        file["gateways"][kernel::GATEWAY_ORIGIN]["key_source"],
        "manual"
    );
    assert_eq!(file["gateways"][kernel::GATEWAY_ORIGIN]["generation"], 1);
    assert_eq!(
        store.get_api_key().unwrap().as_deref(),
        Some("sk-this-build")
    );
}

#[test]
fn a_stale_other_slot_in_an_old_fallback_file_never_brings_back_a_deleted_key() {
    let root = tempdir().expect("tempdir");
    let other = other_origin();
    // The other build deleted its key; this build's old fallback file still has a copy.
    let keychain = Arc::new(Keychain::default());
    std::fs::write(
        root.path().join(FALLBACK_SECRET_FILE_NAME),
        serde_json::json!({"v": 1, "gateways": {
            other: {"api_key": "sk-deleted-by-other-build"},
            kernel::GATEWAY_ORIGIN: {"api_key": "sk-this-build"},
        }})
        .to_string(),
    )
    .unwrap();
    let store = store_on(&keychain, root.path());
    assert_eq!(
        store.get_api_key().unwrap().as_deref(),
        Some("sk-this-build")
    );
    assert_eq!(
        keychain.document(),
        serde_json::json!({"v": 1, "gateways": {
            kernel::GATEWAY_ORIGIN: {"api_key": "sk-this-build"},
        }})
    );
}

#[test]
fn a_write_after_a_failed_keychain_read_keeps_the_other_builds_slot() {
    let other = other_origin();
    let shared =
        serde_json::json!({"v": 1, "gateways": {other: {"api_key": "sk-other-build"}}}).to_string();

    // The keychain recovers before the save: the save merges into what the entry really holds.
    let root = tempdir().expect("tempdir");
    let keychain = Keychain::holding(&shared);
    keychain.refuse_reads.store(true, Ordering::SeqCst);
    let store = store_on(&keychain, root.path());
    assert_eq!(store.get_api_key().unwrap(), None);
    assert!(store.is_degraded());
    keychain.refuse_reads.store(false, Ordering::SeqCst);
    store.set_api_key("sk-this-build").unwrap();
    let recovered_doc = keychain.document();
    assert_eq!(
        recovered_doc["gateways"][other],
        serde_json::json!({"api_key": "sk-other-build"})
    );
    assert_eq!(
        recovered_doc["gateways"][kernel::GATEWAY_ORIGIN]["api_key"],
        "sk-this-build"
    );
    assert_eq!(
        recovered_doc["gateways"][kernel::GATEWAY_ORIGIN]["key_source"],
        "manual"
    );
    assert_eq!(
        recovered_doc["gateways"][kernel::GATEWAY_ORIGIN]["generation"],
        1
    );

    // Clearing the key never deletes the entry the other build still uses.
    let root = tempdir().expect("tempdir");
    let keychain = Keychain::holding(&shared);
    keychain.refuse_reads.store(true, Ordering::SeqCst);
    let store = store_on(&keychain, root.path());
    assert_eq!(store.get_api_key().unwrap(), None);
    keychain.refuse_reads.store(false, Ordering::SeqCst);
    store.delete_api_key().unwrap();
    assert_eq!(keychain.value().as_deref(), Some(shared.as_str()));

    // The keychain stays unreadable: the entry is left alone, the save goes to the own file.
    let root = tempdir().expect("tempdir");
    let keychain = Keychain::holding(&shared);
    keychain.refuse_reads.store(true, Ordering::SeqCst);
    let store = store_on(&keychain, root.path());
    store.set_api_key("sk-this-build").unwrap();
    assert!(store.is_degraded());
    assert_eq!(keychain.value().as_deref(), Some(shared.as_str()));
    let file: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.path().join(FALLBACK_SECRET_FILE_NAME)).unwrap(),
    )
    .unwrap();
    assert_eq!(
        file["gateways"][kernel::GATEWAY_ORIGIN]["api_key"],
        "sk-this-build"
    );
    assert!(file["gateways"].get(other).is_none());
    store.delete_api_key().unwrap();
    assert_eq!(keychain.value().as_deref(), Some(shared.as_str()));
    assert_eq!(store.get_api_key().unwrap(), None);
}

#[test]
fn a_failed_keychain_delete_of_the_last_key_stays_deleted_after_a_restart() {
    let root = tempdir().expect("tempdir");
    let keychain = Keychain::holding(
        &serde_json::json!({"v": 1, "gateways": {
            kernel::GATEWAY_ORIGIN: {"api_key": "sk-to-delete"},
        }})
        .to_string(),
    );
    let store = store_on(&keychain, root.path());
    assert_eq!(
        store.get_api_key().unwrap().as_deref(),
        Some("sk-to-delete")
    );
    keychain.refuse_writes.store(true, Ordering::SeqCst);
    store.delete_api_key().unwrap();
    assert!(store.is_degraded());
    assert_eq!(store.get_api_key().unwrap(), None);

    // Next start, keychain healthy again.
    keychain.refuse_writes.store(false, Ordering::SeqCst);
    let restarted = store_on(&keychain, root.path());
    assert_eq!(
        restarted.get_api_key().unwrap(),
        None,
        "the deleted key came back"
    );
    let tomb_doc = keychain.document();
    assert!(
        tomb_doc["gateways"][kernel::GATEWAY_ORIGIN]
            .get("api_key")
            .is_none(),
        "the deletion tombstone reached the keychain"
    );
    assert_eq!(
        tomb_doc["gateways"][kernel::GATEWAY_ORIGIN]["generation"],
        1
    );
    assert!(!root.path().join(FALLBACK_SECRET_FILE_NAME).exists());
}

#[test]
fn a_running_build_never_overwrites_a_slot_the_other_build_saved_after_it_started() {
    let root = tempdir().expect("tempdir");
    let other = other_origin();
    let keychain = Keychain::holding(
        &serde_json::json!({"v": 1, "gateways": {other: {"api_key": "sk-other-old"}}}).to_string(),
    );
    let store = store_on(&keychain, root.path());
    assert_eq!(store.get_api_key().unwrap(), None);

    // The other build, running at the same time, saves a new key.
    keychain
        .inner
        .set_password(
            KEYRING_SERVICE,
            DEFAULT_KEYRING_ACCOUNT,
            &serde_json::json!({"v": 1, "gateways": {other: {"api_key": "sk-other-new"}}})
                .to_string(),
        )
        .unwrap();
    store.set_api_key("sk-this-build").unwrap();
    let merged_doc = keychain.document();
    assert_eq!(
        merged_doc["gateways"][other],
        serde_json::json!({"api_key": "sk-other-new"})
    );
    assert_eq!(
        merged_doc["gateways"][kernel::GATEWAY_ORIGIN]["api_key"],
        "sk-this-build"
    );
    assert_eq!(
        merged_doc["gateways"][kernel::GATEWAY_ORIGIN]["key_source"],
        "manual"
    );
    assert_eq!(
        merged_doc["gateways"][kernel::GATEWAY_ORIGIN]["generation"],
        1
    );

    // A slot the other build added while this build's cache was empty survives a clear.
    let root = tempdir().expect("tempdir");
    let keychain = Arc::new(Keychain::default());
    let store = store_on(&keychain, root.path());
    assert_eq!(store.get_api_key().unwrap(), None);
    let added =
        serde_json::json!({"v": 1, "gateways": {other: {"api_key": "sk-other"}}}).to_string();
    keychain
        .inner
        .set_password(KEYRING_SERVICE, DEFAULT_KEYRING_ACCOUNT, &added)
        .unwrap();
    store.delete_api_key().unwrap();
    assert_eq!(keychain.value().as_deref(), Some(added.as_str()));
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

#[test]
fn the_file_backend_never_overwrites_a_newer_or_unreadable_document() {
    for (stored, code) in [
        (r#"{"v":2,"gateways":{}}"#, "STO-025"),
        ("{broken", "STO-026"),
    ] {
        let root = tempdir().expect("tempdir");
        let db = root.path().join("state.sqlite3");
        let fallback = root.path().join(FALLBACK_SECRET_FILE_NAME);
        let store =
            KeyringSecretStore::for_db_path_with_mode(&db, SecretBackendMode::File).unwrap();
        store.set_api_key("sk-first").unwrap();

        std::fs::write(&fallback, stored).unwrap();
        assert_eq!(store.get_api_key().unwrap_err().code(), code);
        assert_eq!(store.get_cached_api_key(), None);
        assert_eq!(store.set_api_key("sk-second").unwrap_err().code(), code);
        assert_eq!(store.delete_api_key().unwrap_err().code(), code);
        assert_eq!(std::fs::read_to_string(&fallback).unwrap(), stored);
    }
}

fn leftover_temporary_copies(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".tmp"))
        .collect()
}

#[test]
fn a_temporary_copy_left_by_a_crash_is_removed_on_delete_and_on_keychain_load() {
    // File backend: deleting the key removes the temporary copy too.
    let root = tempdir().expect("tempdir");
    let db = root.path().join("state.sqlite3");
    let store = KeyringSecretStore::for_db_path_with_mode(&db, SecretBackendMode::File).unwrap();
    store.set_api_key("sk-file").unwrap();
    std::fs::write(root.path().join(".noexp_secret.tmp"), "sk-crashed-copy").unwrap();
    store.delete_api_key().unwrap();
    assert!(leftover_temporary_copies(root.path()).is_empty());

    // Palace key files (ADR-017): deleting the palace's key removes its temporary copy.
    let palaces = crate::PalaceSecretStore::new(root.path());
    palaces.set_api_key("p", "qdrant-key").unwrap();
    std::fs::write(
        root.path().join(".noexp_palace_p.secret.tmp"),
        "qdrant-copy",
    )
    .unwrap();
    palaces.delete_api_key("p").unwrap();
    assert!(leftover_temporary_copies(root.path()).is_empty());
    assert!(!root.path().join(".noexp_palace_p.secret").exists());

    // Keychain backend: the first load removes a copy left by an earlier degraded run.
    let root = tempdir().expect("tempdir");
    let keychain = Arc::new(Keychain::default());
    std::fs::write(root.path().join(".noexp_secret.tmp"), "sk-crashed-copy").unwrap();
    let store = store_on(&keychain, root.path());
    assert_eq!(store.get_api_key().unwrap(), None);
    assert!(leftover_temporary_copies(root.path()).is_empty());
}

#[test]
fn an_entry_the_other_build_made_newer_or_unreadable_after_loading_is_never_overwritten() {
    for (stored, code) in [
        (r#"{"v":2,"gateways":{}}"#, "STO-025"),
        ("{broken", "STO-026"),
    ] {
        let root = tempdir().expect("tempdir");
        let keychain = Keychain::holding(
            &serde_json::json!({"v": 1, "gateways": {
                kernel::GATEWAY_ORIGIN: {"api_key": "sk-loaded"},
            }})
            .to_string(),
        );
        let store = store_on(&keychain, root.path());
        assert_eq!(store.get_api_key().unwrap().as_deref(), Some("sk-loaded"));

        // The other build, running at the same time, upgrades or corrupts the shared entry.
        keychain
            .inner
            .set_password(KEYRING_SERVICE, DEFAULT_KEYRING_ACCOUNT, stored)
            .unwrap();
        assert_eq!(store.set_api_key("sk-new").unwrap_err().code(), code);
        assert_eq!(keychain.value().as_deref(), Some(stored));
        assert_eq!(store.delete_api_key().unwrap_err().code(), code);
        assert_eq!(keychain.value().as_deref(), Some(stored));
        // The cached older copy is no longer handed out.
        assert_eq!(store.get_api_key().unwrap_err().code(), code);
        assert!(!root.path().join(FALLBACK_SECRET_FILE_NAME).exists());
    }
}

#[test]
fn an_unreadable_fallback_file_never_blocks_a_working_keychain_key() {
    let entry = serde_json::json!({"v": 1, "gateways": {
        kernel::GATEWAY_ORIGIN: {"api_key": "sk-keychain"},
    }})
    .to_string();
    let cases: [(&str, fn(&Path)); 3] = [
        ("not JSON", |path| std::fs::write(path, "{broken").unwrap()),
        ("newer document", |path| {
            std::fs::write(path, r#"{"v":2,"gateways":{}}"#).unwrap()
        }),
        ("directory", |path| {
            std::fs::create_dir(path).unwrap();
            std::fs::write(path.join("keep"), "x").unwrap();
        }),
    ];
    for (case, make) in cases {
        let root = tempdir().expect("tempdir");
        make(&root.path().join(FALLBACK_SECRET_FILE_NAME));
        let keychain = Keychain::holding(&entry);
        let store = store_on(&keychain, root.path());
        assert_eq!(
            store.get_api_key().unwrap().as_deref(),
            Some("sk-keychain"),
            "{case}"
        );
        assert!(
            matches!(store.last_op(), SecretLastOp::Failed { op, .. } if op == "read"),
            "{case}: the ignored file is reported"
        );
        store.set_api_key("sk-replaced").unwrap();
        assert_eq!(
            keychain.document()["gateways"][kernel::GATEWAY_ORIGIN]["api_key"],
            "sk-replaced",
            "{case}"
        );
        assert_eq!(
            store.get_api_key().unwrap().as_deref(),
            Some("sk-replaced"),
            "{case}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_fallback_file_left_behind_by_a_keychain_write_is_reported_not_hidden() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempdir().expect("tempdir");
    let data = root.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let keychain = Arc::new(Keychain::default());
    let store = store_on(&keychain, &data);
    assert_eq!(store.get_api_key().unwrap(), None);

    // A read-before-write failure sends the key only to this build's fallback file.
    keychain.refuse_reads.store(true, Ordering::SeqCst);
    store.set_api_key("sk-old").unwrap();
    keychain.refuse_reads.store(false, Ordering::SeqCst);
    assert!(data.join(FALLBACK_SECRET_FILE_NAME).exists());

    // The keychain works again but the fallback file can no longer be removed.
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o500)).unwrap();
    let deleted = store.delete_api_key();
    let replaced = store.set_api_key("sk-new");
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700)).unwrap();

    // The stale file would bring the old key back on the next start, so neither change is
    // reported as done.
    assert_eq!(deleted.unwrap_err().code(), "STO-014");
    assert_eq!(replaced.unwrap_err().code(), "STO-014");
    assert!(store.is_degraded());
    assert!(matches!(
        store.last_op(),
        SecretLastOp::Failed { error_code, .. } if error_code == "STO-014"
    ));
}

fn sign_in(refresh_token: &str) -> GatewaySignIn {
    GatewaySignIn {
        client_id: "mcp_client_1".into(),
        refresh_token: Secret::new(refresh_token),
    }
}

/// ACCT-SIGNIN-01: the sign-in lives in this build's slot of the single entry, next to the key,
/// and survives a restart (a new store reading the same entry) and a key deletion.
#[test]
fn the_sign_in_is_saved_in_this_builds_slot_next_to_the_key() {
    let root = tempdir().expect("tempdir");
    let other = other_origin();
    let keychain = Keychain::holding(
        &serde_json::json!({"v": 1, "gateways": {other: {"api_key": "sk-other-build"}}})
            .to_string(),
    );
    let store = store_on(&keychain, root.path());
    assert!(store.get_sign_in().unwrap().is_none(), "not signed in yet");
    store.set_api_key("sk-this-build").unwrap();
    store.set_sign_in(&sign_in("app_rt_first")).unwrap();
    let signed_doc = keychain.document();
    assert_eq!(
        signed_doc["gateways"][other],
        serde_json::json!({"api_key": "sk-other-build"})
    );
    assert_eq!(
        signed_doc["gateways"][kernel::GATEWAY_ORIGIN]["api_key"],
        "sk-this-build"
    );
    assert_eq!(
        signed_doc["gateways"][kernel::GATEWAY_ORIGIN]["key_source"],
        "manual"
    );
    assert_eq!(
        signed_doc["gateways"][kernel::GATEWAY_ORIGIN]["oauth"],
        serde_json::json!({"client_id": "mcp_client_1", "refresh_token": "app_rt_first"})
    );
    assert_eq!(
        signed_doc["gateways"][kernel::GATEWAY_ORIGIN]["generation"],
        2
    );
    assert_eq!(keychain.inner.entries.lock().unwrap().len(), 1);

    let restarted = store_on(&keychain, root.path());
    let saved = restarted.get_sign_in().unwrap().expect("signed in");
    assert_eq!(saved.client_id, "mcp_client_1");
    assert_eq!(saved.refresh_token.expose(), "app_rt_first");

    restarted.delete_api_key().unwrap();
    let kept = restarted.get_sign_in().unwrap().expect("still signed in");
    assert_eq!(kept.refresh_token.expose(), "app_rt_first");
    let slot_after = &keychain.document()["gateways"][kernel::GATEWAY_ORIGIN];
    assert!(
        slot_after.get("api_key").is_none() && slot_after.get("key_source").is_none(),
        "deleting the key clears only the key fields"
    );
    assert_eq!(
        slot_after["oauth"],
        serde_json::json!({"client_id": "mcp_client_1", "refresh_token": "app_rt_first"})
    );
    assert_eq!(slot_after["generation"], 3);
}

/// A refused keychain write keeps the sign-in in this build's 0600 fallback file; when that file
/// cannot be written either the save is an error, so the caller never uses an unsaved token.
#[test]
fn a_sign_in_that_reaches_neither_the_keychain_nor_the_fallback_file_is_an_error() {
    let root = tempdir().expect("tempdir");
    let keychain = Arc::new(Keychain::default());
    keychain.refuse_writes.store(true, Ordering::SeqCst);
    let store = store_on(&keychain, root.path());
    store.set_sign_in(&sign_in("app_rt_saved")).unwrap();
    assert!(store.is_degraded());
    let fallback = root.path().join(FALLBACK_SECRET_FILE_NAME);
    let file: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&fallback).unwrap()).unwrap();
    assert_eq!(
        file["gateways"][kernel::GATEWAY_ORIGIN]["oauth"]["refresh_token"],
        "app_rt_saved"
    );

    std::fs::remove_file(&fallback).unwrap();
    std::fs::create_dir(&fallback).unwrap();
    std::fs::write(fallback.join("keep"), "x").unwrap();
    let err = store.set_sign_in(&sign_in("app_rt_lost")).unwrap_err();
    assert_eq!(err.code(), "STO-013", "{err}");
}

#[test]
fn a_slot_with_an_unreadable_sign_in_is_left_unchanged() {
    let root = tempdir().expect("tempdir");
    let stored = serde_json::json!({"v": 1, "gateways": {
        kernel::GATEWAY_ORIGIN: {"api_key": "sk-x", "oauth": {"client_id": 7}},
    }})
    .to_string();
    let keychain = Keychain::holding(&stored);
    let store = store_on(&keychain, root.path());
    assert_eq!(store.get_sign_in().unwrap_err().code(), "STO-026");
    assert_eq!(
        store.set_sign_in(&sign_in("app_rt_x")).unwrap_err().code(),
        "STO-026"
    );
    assert_eq!(keychain.value().as_deref(), Some(stored.as_str()));
}

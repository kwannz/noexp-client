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
        self.entries
            .lock()
            .unwrap()
            .insert((service.to_string(), account.to_string()), secret.to_string());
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
fn legacy_hashed_entry_migrates_once_to_fixed_gateway_api_key_and_deletes_old_entry() {
    let root = tempdir().expect("tempdir");
    let custom_dir = root.path().join("custom-workspace");
    fs::create_dir_all(&custom_dir).expect("create custom dir");
    let legacy_account = legacy_hashed_account_for_dir(&custom_dir)
        .expect("non-default dir should produce legacy account for migration");
    assert!(legacy_account.starts_with("gateway_api_key:"));

    let provider = Arc::new(InMemoryProvider::default());
    provider
        .set_password(KEYRING_SERVICE, &legacy_account, "sk-legacy-migrated-5555")
        .expect("seed legacy entry");

    let store = KeyringSecretStore::with_provider_and_legacy(
        KEYRING_SERVICE,
        DEFAULT_KEYRING_ACCOUNT,
        Some(legacy_account.clone()),
        custom_dir.join(FALLBACK_SECRET_FILE_NAME),
        Arc::clone(&provider) as Arc<dyn KeyringProvider>,
    );

    // First read migrates legacy hashed entry to fixed constant account and deletes legacy.
    assert_eq!(
        store.get_api_key().expect("first read").as_deref(),
        Some("sk-legacy-migrated-5555")
    );
    // Subsequent reads are served purely from in-memory cache.
    assert_eq!(
        store.get_api_key().expect("second read").as_deref(),
        Some("sk-legacy-migrated-5555")
    );

    let entries = provider.entries.lock().unwrap();
    assert_eq!(
        entries.get(&(KEYRING_SERVICE.to_string(), DEFAULT_KEYRING_ACCOUNT.to_string())),
        Some(&"sk-legacy-migrated-5555".to_string()),
        "secret must now live under fixed constant gateway_api_key"
    );
    assert!(
        !entries.contains_key(&(KEYRING_SERVICE.to_string(), legacy_account)),
        "legacy hashed keychain entry must be deleted after migration"
    );
    // Exactly 2 provider reads during first load (1 miss on fixed + 1 hit on legacy), 0 on cached reads.
    assert_eq!(provider.get_calls.load(Ordering::SeqCst), 2);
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
    let _first = store.load_from_provider_once(&provider_dyn).expect("first read");
    let _second = store.load_from_provider_once(&provider_dyn);
}

#[test]
fn windows_verbatim_prefix_normalization_matches_standard_path() {
    assert_eq!(
        normalize_path_for_account_hash(r"\\?\C:\Users\Alice\noexp"),
        r"C:\Users\Alice\noexp"
    );
    assert_eq!(
        normalize_path_for_account_hash(r"\\?\UNC\fileserver\share\noexp"),
        r"\\fileserver\share\noexp"
    );
    assert_eq!(
        fnv1a_64(normalize_path_for_account_hash(r"\\?\C:\Users\Alice\noexp").as_bytes()),
        fnv1a_64(r"C:\Users\Alice\noexp".as_bytes())
    );
}

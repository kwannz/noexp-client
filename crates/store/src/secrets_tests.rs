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

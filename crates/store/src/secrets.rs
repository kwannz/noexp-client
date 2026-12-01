use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kernel::{AppError, AppResult, ErrorClass};

use crate::instance_lock::InstanceLock;

pub const KEYRING_SERVICE: &str = "ai.noexp.workspace";
pub const DEFAULT_KEYRING_ACCOUNT: &str = "gateway_api_key";
pub const FALLBACK_SECRET_FILE_NAME: &str = ".noexp_secret";

/// Process-wide counter guarding the invariant that each process reads the real
/// OS keychain's `gateway_api_key` entry at most once.
static OS_KEYCHAIN_MAIN_READS: AtomicUsize = AtomicUsize::new(0);

/// Storage abstraction for the gateway API key so SQLite never stores plaintext secrets.
pub trait SecretBackend: Send + Sync {
    fn get_api_key(&self) -> AppResult<Option<String>>;
    fn set_api_key(&self, key: &str) -> AppResult<()>;
    fn delete_api_key(&self) -> AppResult<()>;
    fn is_degraded(&self) -> bool;
}

/// Low-level OS keychain provider, abstracted for deterministic fallback testing.
pub trait KeyringProvider: Send + Sync {
    fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, String>;
    fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), String>;
    fn delete_password(&self, service: &str, account: &str) -> Result<(), String>;
}

/// Explicit selection of how credentials are persisted.
///
/// Invariant (Card 1 Item 3 / U5):
/// - ONLY the `desktop` and `server` binary entrypoints may select `OsKeychain`
///   via `SecretBackendMode::from_entrypoint_env()`.
/// - All library defaults (`SqliteStore::open`, `AppContext::open`, `ServerConfig::default`,
///   plain `cargo test`) default to `File` and can never touch the host OS keychain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretBackendMode {
    OsKeychain,
    File,
    TestBlockedOsKeychain,
}

impl SecretBackendMode {
    fn parse_test_mode_env(default_when_absent: bool) -> AppResult<bool> {
        match std::env::var("NOEXP_TEST_MODE") {
            Ok(value) if value == "1" => Ok(true),
            Ok(value) if value == "0" => Ok(default_when_absent),
            Err(std::env::VarError::NotPresent) => Ok(default_when_absent),
            Ok(_) | Err(std::env::VarError::NotUnicode(_)) => Err(AppError::coded(
                "STO-016",
                ErrorClass::UserFixable,
                "NOEXP_TEST_MODE must be 0 or 1",
            )),
        }
    }

    /// Resolves the secret backend for the two production program entrypoints
    /// (`desktop` and `server`). Defaults to `OsKeychain` unless `NOEXP_SECRET_BACKEND=file`
    /// or `NOEXP_TEST_MODE=1` is set.
    pub fn from_entrypoint_env() -> AppResult<Self> {
        let test_mode = Self::parse_test_mode_env(cfg!(test))?;
        match std::env::var("NOEXP_SECRET_BACKEND") {
            Ok(value) if value == "file" => Ok(Self::File),
            Ok(value) if value == "os" => {
                if test_mode {
                    Ok(Self::TestBlockedOsKeychain)
                } else {
                    Ok(Self::OsKeychain)
                }
            }
            Err(std::env::VarError::NotPresent) => {
                if test_mode {
                    Ok(Self::TestBlockedOsKeychain)
                } else {
                    Ok(Self::OsKeychain)
                }
            }
            Ok(_) | Err(std::env::VarError::NotUnicode(_)) => Err(AppError::coded(
                "STO-016",
                ErrorClass::UserFixable,
                "NOEXP_SECRET_BACKEND must be os or file",
            )),
        }
    }

    /// Resolves the secret backend for non-entrypoint callers (`SqliteStore::open`,
    /// tests, and helpers). Never returns `OsKeychain`: defaults to `File` even
    /// under plain `cargo test` with no environment variables, and maps explicit
    /// `NOEXP_SECRET_BACKEND=os` to `TestBlockedOsKeychain` so any attempt panics.
    pub fn from_non_entrypoint_env() -> AppResult<Self> {
        let _test_mode = Self::parse_test_mode_env(true)?;
        match std::env::var("NOEXP_SECRET_BACKEND") {
            Ok(value) if value == "file" => Ok(Self::File),
            Err(std::env::VarError::NotPresent) => Ok(Self::File),
            Ok(value) if value == "os" => Ok(Self::TestBlockedOsKeychain),
            Ok(_) | Err(std::env::VarError::NotUnicode(_)) => Err(AppError::coded(
                "STO-016",
                ErrorClass::UserFixable,
                "NOEXP_SECRET_BACKEND must be os or file",
            )),
        }
    }
}

struct OsKeyringProvider {
    test_mode: bool,
}

impl OsKeyringProvider {
    fn entry(&self, service: &str, account: &str) -> Result<keyring::Entry, String> {
        assert!(
            !self.test_mode,
            "STO-016 run=none conversation=none: test configuration reached the OS keychain"
        );
        #[cfg(target_os = "linux")]
        check_linux_secret_service_available()?;
        keyring::Entry::new(service, account).map_err(|e| e.to_string())
    }
}

enum SecretProvider {
    Keyring(Arc<dyn KeyringProvider>),
    File,
}

#[derive(Debug, Clone)]
enum SecretCache {
    Unloaded,
    Loaded(Option<String>),
}

/// On Linux, D-Bus Secret Service (`gnome-keyring` / `kwallet`) blocks indefinitely
/// waiting for a GUI unlock prompt when the session keyring is locked and no graphical
/// display is attached (e.g. headless SSH or server deployments). Detect headless
/// sessions immediately so `KeyringSecretStore` degrades cleanly to the explicit `0600`
/// local secret file and surfaces `keychain_degraded = true`.
#[cfg(target_os = "linux")]
fn check_linux_secret_service_available() -> Result<(), String> {
    let has_display = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
    let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    if !has_display && !has_wayland {
        return Err(
            "Headless Linux session without DISPLAY/WAYLAND_DISPLAY; skipping D-Bus Secret Service to prevent locked-keyring hang"
                .to_string(),
        );
    }
    Ok(())
}

impl KeyringProvider for OsKeyringProvider {
    fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, String> {
        let entry = self.entry(service, account)?;
        if service == KEYRING_SERVICE && account == DEFAULT_KEYRING_ACCOUNT {
            let prev = OS_KEYCHAIN_MAIN_READS.fetch_add(1, Ordering::SeqCst);
            if prev > 0 {
                let msg = format!(
                    "STO-017 run=none conversation=none: real OS keychain read attempted more than once in process (count={})",
                    prev + 1
                );
                #[cfg(any(test, debug_assertions))]
                {
                    panic!("{msg}");
                }
                #[cfg(not(any(test, debug_assertions)))]
                {
                    tracing::error!(code = "STO-017", count = prev + 1, "{msg}");
                    return Err(msg);
                }
            }
        }
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(err.to_string()),
        }
    }

    fn set_password(&self, service: &str, account: &str, secret: &str) -> Result<(), String> {
        let entry = self.entry(service, account)?;
        entry.set_password(secret).map_err(|e| e.to_string())
    }

    fn delete_password(&self, service: &str, account: &str) -> Result<(), String> {
        let entry = self.entry(service, account)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    }
}

/// In-memory secret backend used by `SqliteStore::open_in_memory()` so unit tests
/// remain completely isolated from the host OS keychain.
#[derive(Default)]
pub struct MemorySecretStore {
    value: Mutex<Option<String>>,
}

impl SecretBackend for MemorySecretStore {
    fn get_api_key(&self) -> AppResult<Option<String>> {
        let guard = self
            .value
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret mutex poisoned: {e}")))?;
        Ok(guard.clone())
    }

    fn set_api_key(&self, key: &str) -> AppResult<()> {
        let mut guard = self
            .value
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret mutex poisoned: {e}")))?;
        let trimmed = key.trim();
        *guard = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
        Ok(())
    }

    fn delete_api_key(&self) -> AppResult<()> {
        let mut guard = self
            .value
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret mutex poisoned: {e}")))?;
        *guard = None;
        Ok(())
    }

    fn is_degraded(&self) -> bool {
        false
    }
}

/// OS keychain secret store with single-read in-memory caching, fixed single-entry
/// account (`gateway_api_key`) with one-time legacy hashed entry migration, and
/// explicit `0600` local-file degradation when the platform keychain is unavailable.
pub struct KeyringSecretStore {
    service: String,
    account: String,
    legacy_account: Option<String>,
    fallback_path: PathBuf,
    degraded: AtomicBool,
    real_reads: AtomicUsize,
    cache: Mutex<SecretCache>,
    provider: SecretProvider,
}

impl KeyringSecretStore {
    /// Non-entrypoint constructor: resolves via `SecretBackendMode::from_non_entrypoint_env()`,
    /// which defaults to local `0600` file backend and never reaches the real OS keychain.
    pub fn for_db_path(db_path: &Path) -> AppResult<Self> {
        let mode = SecretBackendMode::from_non_entrypoint_env()?;
        Self::for_db_path_with_mode(db_path, mode)
    }

    /// Explicit mode constructor used by `desktop` and `server` entrypoints (which may pass
    /// `SecretBackendMode::OsKeychain`) and by `for_db_path`.
    pub fn for_db_path_with_mode(db_path: &Path, mode: SecretBackendMode) -> AppResult<Self> {
        let data_dir = match db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            Some(parent) => parent,
            None => Path::new("."),
        };
        let fallback_path = data_dir.join(FALLBACK_SECRET_FILE_NAME);
        match mode {
            SecretBackendMode::OsKeychain => Ok(Self::with_provider_and_legacy(
                KEYRING_SERVICE,
                DEFAULT_KEYRING_ACCOUNT,
                legacy_hashed_account_for_dir(data_dir),
                fallback_path,
                Arc::new(OsKeyringProvider { test_mode: false }),
            )),
            SecretBackendMode::TestBlockedOsKeychain => Ok(Self::with_provider_and_legacy(
                KEYRING_SERVICE,
                DEFAULT_KEYRING_ACCOUNT,
                legacy_hashed_account_for_dir(data_dir),
                fallback_path,
                Arc::new(OsKeyringProvider { test_mode: true }),
            )),
            SecretBackendMode::File => Ok(Self::for_file_backend(fallback_path)),
        }
    }

    /// Explicit `0600` file-backed secret store that never touches the OS keychain.
    pub fn for_file_backend(fallback_path: PathBuf) -> Self {
        tracing::debug!(
            code = "STO-010",
            fallback = %fallback_path.display(),
            "Configured local 0600 secret file backend; keychain_degraded=true"
        );
        Self {
            service: KEYRING_SERVICE.into(),
            account: DEFAULT_KEYRING_ACCOUNT.into(),
            legacy_account: None,
            fallback_path,
            degraded: AtomicBool::new(true),
            real_reads: AtomicUsize::new(0),
            cache: Mutex::new(SecretCache::Unloaded),
            provider: SecretProvider::File,
        }
    }

    pub fn with_provider(
        service: impl Into<String>,
        account: impl Into<String>,
        fallback_path: PathBuf,
        provider: Arc<dyn KeyringProvider>,
    ) -> Self {
        Self::with_provider_and_legacy(service, account, None, fallback_path, provider)
    }

    pub fn with_provider_and_legacy(
        service: impl Into<String>,
        account: impl Into<String>,
        legacy_account: Option<String>,
        fallback_path: PathBuf,
        provider: Arc<dyn KeyringProvider>,
    ) -> Self {
        Self {
            service: service.into(),
            account: account.into(),
            legacy_account,
            fallback_path,
            degraded: AtomicBool::new(false),
            real_reads: AtomicUsize::new(0),
            cache: Mutex::new(SecretCache::Unloaded),
            provider: SecretProvider::Keyring(provider),
        }
    }

    pub fn fallback_path(&self) -> &Path {
        &self.fallback_path
    }

    fn load_from_provider_once(&self, provider: &Arc<dyn KeyringProvider>) -> AppResult<Option<String>> {
        let prev = self.real_reads.fetch_add(1, Ordering::SeqCst);
        if prev > 0 {
            #[allow(unreachable_code)]
            return Err(kernel::bug!(
                "STO-017",
                "run=none conversation=none: keychain store attempted real provider read more than once (count={})",
                prev + 1
            ));
        }

        match provider.get_password(&self.service, &self.account) {
            Ok(Some(secret)) => {
                let trimmed = secret.trim().to_string();
                self.degraded.store(false, Ordering::Relaxed);
                if trimmed.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(trimmed))
                }
            }
            Ok(None) => {
                // One-time migration from legacy path-hashed account (`gateway_api_key:<hash>`)
                // into the single fixed constant account (`gateway_api_key`), then delete legacy.
                if let Some(ref legacy) = self.legacy_account {
                    if legacy != &self.account {
                        match provider.get_password(&self.service, legacy) {
                            Ok(Some(legacy_secret)) => {
                                let trimmed = legacy_secret.trim().to_string();
                                if !trimmed.is_empty() {
                                    match provider.set_password(&self.service, &self.account, &trimmed) {
                                        Ok(()) => {
                                            if let Err(err) = provider.delete_password(&self.service, legacy) {
                                                tracing::warn!(
                                                    code = "STO-018",
                                                    error = %err,
                                                    "Migrated legacy hashed keychain entry to fixed gateway_api_key but failed to delete legacy entry"
                                                );
                                            } else {
                                                tracing::info!(
                                                    code = "STO-018",
                                                    "Migrated legacy hashed keychain entry to fixed gateway_api_key and removed legacy entry"
                                                );
                                            }
                                            self.degraded.store(false, Ordering::Relaxed);
                                            if let Err(err) = self.remove_fallback_file() {
                                                tracing::warn!(
                                                    code = "STO-014",
                                                    error = %err,
                                                    "Migrated legacy keychain entry but failed to remove fallback file"
                                                );
                                            }
                                            return Ok(Some(trimmed));
                                        }
                                        Err(err) => {
                                            tracing::warn!(
                                                code = "STO-018",
                                                error = %err,
                                                "Failed to write migrated secret to fixed gateway_api_key; falling back to local 0600 file"
                                            );
                                            self.degraded.store(true, Ordering::Relaxed);
                                            return Ok(Some(trimmed));
                                        }
                                    }
                                }
                            }
                            Ok(None) => {}
                            Err(err) => {
                                tracing::warn!(
                                    code = "STO-018",
                                    error = %err,
                                    "Legacy hashed keychain entry probe failed; continuing"
                                );
                            }
                        }
                    }
                }

                // Keyring is healthy; if a fallback file exists from a previous degraded run,
                // promote it into the OS keychain and remove the local fallback file.
                if let Some(fallback_secret) = self.read_fallback_file()? {
                    match provider.set_password(&self.service, &self.account, &fallback_secret) {
                        Ok(()) => {
                            self.degraded.store(false, Ordering::Relaxed);
                            if let Err(err) = self.remove_fallback_file() {
                                tracing::warn!(
                                    code = "STO-014",
                                    error = %err,
                                    "Promoted API key to OS keychain but failed to remove fallback file"
                                );
                            }
                            Ok(Some(fallback_secret))
                        }
                        Err(err) => {
                            self.degraded.store(true, Ordering::Relaxed);
                            tracing::warn!(
                                code = "STO-010",
                                error = %err,
                                fallback = %self.fallback_path.display(),
                                "OS keychain unavailable during secret promotion; continuing in degraded 0600 file mode"
                            );
                            Ok(Some(fallback_secret))
                        }
                    }
                } else {
                    self.degraded.store(false, Ordering::Relaxed);
                    Ok(None)
                }
            }
            Err(err) => {
                self.degraded.store(true, Ordering::Relaxed);
                tracing::warn!(
                    code = "STO-010",
                    error = %err,
                    fallback = %self.fallback_path.display(),
                    "OS keychain unavailable; falling back to local 0600 secret file"
                );
                self.read_fallback_file()
            }
        }
    }

    fn read_fallback_file(&self) -> AppResult<Option<String>> {
        match fs::read_to_string(&self.fallback_path) {
            Ok(raw) => {
                let trimmed = raw.trim().to_string();
                if trimmed.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(trimmed))
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(AppError::coded(
                "STO-012",
                ErrorClass::UserFixable,
                format!(
                    "Failed to read local secret fallback file '{}'",
                    self.fallback_path.display()
                ),
            )
            .with_cause(err.to_string())),
        }
    }

    fn write_fallback_file(&self, key: &str) -> AppResult<()> {
        if let Some(parent) = self.fallback_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let mut opts = OpenOptions::new();
        opts.create(true).write(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }

        let mut file = opts.open(&self.fallback_path).map_err(|err| {
            AppError::coded(
                "STO-013",
                ErrorClass::UserFixable,
                format!(
                    "Failed to create local secret fallback file '{}'",
                    self.fallback_path.display()
                ),
            )
            .with_cause(err.to_string())
        })?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = fs::Permissions::from_mode(0o600);
            fs::set_permissions(&self.fallback_path, perms).map_err(|err| {
                AppError::coded(
                    "STO-013",
                    ErrorClass::UserFixable,
                    format!(
                        "Failed to tighten permissions on '{}'",
                        self.fallback_path.display()
                    ),
                )
                .with_cause(err.to_string())
            })?;
        }

        file.write_all(key.as_bytes()).map_err(|err| {
            AppError::coded(
                "STO-013",
                ErrorClass::UserFixable,
                format!(
                    "Failed to write local secret fallback file '{}'",
                    self.fallback_path.display()
                ),
            )
            .with_cause(err.to_string())
        })?;
        file.flush()?;
        Ok(())
    }

    fn remove_fallback_file(&self) -> AppResult<()> {
        match fs::remove_file(&self.fallback_path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(AppError::coded(
                "STO-014",
                ErrorClass::UserFixable,
                format!(
                    "Failed to remove local secret fallback file '{}'",
                    self.fallback_path.display()
                ),
            )
            .with_cause(err.to_string())),
        }
    }
}

impl SecretBackend for KeyringSecretStore {
    fn get_api_key(&self) -> AppResult<Option<String>> {
        let provider = match &self.provider {
            SecretProvider::File => return self.read_fallback_file(),
            SecretProvider::Keyring(provider) => provider,
        };
        let mut guard = self
            .cache
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret cache mutex poisoned: {e}")))?;
        match &*guard {
            SecretCache::Loaded(cached) => Ok(cached.clone()),
            SecretCache::Unloaded => {
                let loaded = self.load_from_provider_once(provider)?;
                *guard = SecretCache::Loaded(loaded.clone());
                Ok(loaded)
            }
        }
    }

    fn set_api_key(&self, key: &str) -> AppResult<()> {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return self.delete_api_key();
        }
        let provider = match &self.provider {
            SecretProvider::File => return self.write_fallback_file(trimmed),
            SecretProvider::Keyring(provider) => provider,
        };
        let mut guard = self
            .cache
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret cache mutex poisoned: {e}")))?;
        match provider.set_password(&self.service, &self.account, trimmed) {
            Ok(()) => {
                self.degraded.store(false, Ordering::Relaxed);
                if let Err(err) = self.remove_fallback_file() {
                    tracing::warn!(
                        code = "STO-014",
                        error = %err,
                        "Stored API key in OS keychain but failed to remove old fallback file"
                    );
                }
                *guard = SecretCache::Loaded(Some(trimmed.to_string()));
                Ok(())
            }
            Err(err) => {
                self.degraded.store(true, Ordering::Relaxed);
                tracing::warn!(
                    code = "STO-010",
                    error = %err,
                    fallback = %self.fallback_path.display(),
                    "OS keychain unavailable; storing API key in local 0600 fallback file"
                );
                self.write_fallback_file(trimmed)?;
                *guard = SecretCache::Loaded(Some(trimmed.to_string()));
                Ok(())
            }
        }
    }

    fn delete_api_key(&self) -> AppResult<()> {
        let provider = match &self.provider {
            SecretProvider::File => return self.remove_fallback_file(),
            SecretProvider::Keyring(provider) => provider,
        };
        let mut guard = self
            .cache
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret cache mutex poisoned: {e}")))?;
        if let Err(err) = provider.delete_password(&self.service, &self.account) {
            self.degraded.store(true, Ordering::Relaxed);
            tracing::warn!(
                code = "STO-010",
                error = %err,
                "OS keychain unavailable while deleting API key; clearing fallback file"
            );
        }
        self.remove_fallback_file()?;
        *guard = SecretCache::Loaded(None);
        Ok(())
    }

    fn is_degraded(&self) -> bool {
        self.degraded.load(Ordering::Relaxed)
    }
}

/// Strips Windows extended-length verbatim path prefixes (`\\?\` and `\\?\UNC\`) so
/// legacy path-hashed keychain accounts resolve identically across platforms.
pub fn normalize_path_for_account_hash(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(unc_rest) = trimmed.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc_rest}");
    }
    if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
        return rest.to_string();
    }
    trimmed.to_string()
}

/// Computes the legacy path-hashed keychain account (`gateway_api_key:<hash>`) ONLY for
/// one-time migration into the fixed constant `gateway_api_key` account.
fn legacy_hashed_account_for_dir(data_dir: &Path) -> Option<String> {
    let default_dir = InstanceLock::default_data_dir();
    if data_dir == default_dir {
        return None;
    }
    let canonical = match fs::canonicalize(data_dir) {
        Ok(path) => path,
        Err(_) => data_dir.to_path_buf(),
    };
    let normalized = normalize_path_for_account_hash(&canonical.to_string_lossy());
    let hash = fnv1a_64(normalized.as_bytes());
    Some(format!("{DEFAULT_KEYRING_ACCOUNT}:{hash:016x}"))
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

#[cfg(test)]
mod tests {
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
}

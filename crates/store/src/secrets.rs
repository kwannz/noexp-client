use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kernel::{AppError, AppResult, ErrorClass, Secret, GATEWAY_ORIGIN, OFFICIAL_GATEWAY_ORIGIN};

use crate::secret_document::{Decoded, GatewayDocument};

/// Outcome of the most recent real secret/keychain operation (read, write, or delete).
/// Reported by `diagnose` without re-reading a config flag or performing an extra keychain read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretLastOp {
    NotYetAccessed,
    Succeeded {
        op: String,
        backend: String,
    },
    Failed {
        op: String,
        error_code: String,
        detail: String,
    },
}

pub const KEYRING_SERVICE: &str = "ai.noexp.workspace";
pub const DEFAULT_KEYRING_ACCOUNT: &str = "gateway_api_key";
pub const FALLBACK_SECRET_FILE_NAME: &str = ".noexp_secret";

/// Process-wide counter guarding the invariant that each process reads the real
/// OS keychain's `gateway_api_key` entry at most once.
static OS_KEYCHAIN_MAIN_READS: AtomicUsize = AtomicUsize::new(0);

/// Storage abstraction for the gateway API key so SQLite never stores plaintext secrets.
pub trait SecretBackend: Send + Sync {
    fn get_api_key(&self) -> AppResult<Option<String>>;
    /// Returns the already-cached secret in memory without triggering any OS keychain or disk I/O.
    fn get_cached_api_key(&self) -> Option<String>;
    fn set_api_key(&self, key: &str) -> AppResult<()>;
    fn delete_api_key(&self) -> AppResult<()>;
    fn is_degraded(&self) -> bool;
    /// Returns the recorded outcome of the last real read/write/delete without extra I/O.
    fn last_op(&self) -> SecretLastOp;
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
    /// Resolves the secret backend for the two production program entrypoints
    /// (`desktop` and `server`). Defaults to `OsKeychain` unless `NOEXP_SECRET_BACKEND=file`
    /// or `NOEXP_TEST_MODE=1` is set.
    pub fn from_entrypoint_env() -> AppResult<Self> {
        let test_mode = kernel::test_mode()? || cfg!(test);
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
        kernel::test_mode()?;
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

/// What the store last loaded or wrote: the whole entry value (for the gateway entry, the
/// canonical slot document; for a raw file, the secret itself), or why it cannot be read.
#[derive(Debug, Clone)]
enum SecretCache {
    Unloaded,
    Loaded(Option<Secret>),
    Unreadable { code: String, detail: String },
}

/// How the stored value maps to the key this store hands out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValueFormat {
    /// The value is the secret itself (palace key files, ADR-017).
    Raw,
    /// The value is the per-gateway slot document; this build uses its own slot (ADR-016).
    GatewayDocument,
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
/// remain completely isolated from the host OS keychain. It holds the same slot document as
/// the keychain entry and uses this build's slot.
pub struct MemorySecretStore {
    document: Mutex<GatewayDocument>,
    last_op: Mutex<SecretLastOp>,
}

impl Default for MemorySecretStore {
    fn default() -> Self {
        Self {
            document: Mutex::new(GatewayDocument::empty()),
            last_op: Mutex::new(SecretLastOp::NotYetAccessed),
        }
    }
}

impl MemorySecretStore {
    fn record_op(&self, op: SecretLastOp) {
        let mut guard = self
            .last_op
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = op;
    }
}

impl SecretBackend for MemorySecretStore {
    fn get_api_key(&self) -> AppResult<Option<String>> {
        let guard = self
            .document
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret mutex poisoned: {e}")))?;
        let val = guard.api_key(GATEWAY_ORIGIN);
        drop(guard);
        self.record_op(SecretLastOp::Succeeded {
            op: "read".to_string(),
            backend: "memory".to_string(),
        });
        Ok(val)
    }

    fn get_cached_api_key(&self) -> Option<String> {
        self.document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .api_key(GATEWAY_ORIGIN)
    }

    fn set_api_key(&self, key: &str) -> AppResult<()> {
        let mut guard = self
            .document
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret mutex poisoned: {e}")))?;
        guard.set_api_key(GATEWAY_ORIGIN, Some(key));
        drop(guard);
        self.record_op(SecretLastOp::Succeeded {
            op: "write".to_string(),
            backend: "memory".to_string(),
        });
        Ok(())
    }

    fn delete_api_key(&self) -> AppResult<()> {
        let mut guard = self
            .document
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret mutex poisoned: {e}")))?;
        guard.set_api_key(GATEWAY_ORIGIN, None);
        drop(guard);
        self.record_op(SecretLastOp::Succeeded {
            op: "delete".to_string(),
            backend: "memory".to_string(),
        });
        Ok(())
    }

    fn is_degraded(&self) -> bool {
        false
    }

    fn last_op(&self) -> SecretLastOp {
        self.last_op
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

/// The single OS keychain entry (`ai.noexp.workspace` / `gateway_api_key`) with single-read
/// in-memory caching and explicit `0600` local-file degradation when the platform keychain is
/// unavailable. The entry holds one slot per gateway origin; a build only uses its own slot
/// (ADR-016), so official and gray builds share the entry without sharing a key.
pub struct KeyringSecretStore {
    service: String,
    account: String,
    fallback_path: PathBuf,
    format: ValueFormat,
    degraded: AtomicBool,
    real_reads: AtomicUsize,
    cache: Mutex<SecretCache>,
    last_op: Mutex<SecretLastOp>,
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
            SecretBackendMode::OsKeychain => Ok(Self::with_provider(
                KEYRING_SERVICE,
                DEFAULT_KEYRING_ACCOUNT,
                fallback_path,
                Arc::new(OsKeyringProvider { test_mode: false }),
            )),
            SecretBackendMode::TestBlockedOsKeychain => Ok(Self::with_provider(
                KEYRING_SERVICE,
                DEFAULT_KEYRING_ACCOUNT,
                fallback_path,
                Arc::new(OsKeyringProvider { test_mode: true }),
            )),
            SecretBackendMode::File => {
                let mut store = Self::for_file_backend(fallback_path);
                store.format = ValueFormat::GatewayDocument;
                Ok(store)
            }
        }
    }

    /// Explicit `0600` file-backed secret store that never touches the OS keychain. The file
    /// holds the secret itself (palace keys, ADR-017).
    pub fn for_file_backend(fallback_path: PathBuf) -> Self {
        tracing::debug!(
            code = "STO-010",
            fallback = %fallback_path.display(),
            "Configured local 0600 secret file backend; keychain_degraded=true"
        );
        Self {
            service: KEYRING_SERVICE.into(),
            account: DEFAULT_KEYRING_ACCOUNT.into(),
            fallback_path,
            format: ValueFormat::Raw,
            degraded: AtomicBool::new(true),
            real_reads: AtomicUsize::new(0),
            cache: Mutex::new(SecretCache::Unloaded),
            last_op: Mutex::new(SecretLastOp::NotYetAccessed),
            provider: SecretProvider::File,
        }
    }

    // integration-test-hook: crates/store/tests/secret_configuration.rs and crates/app/tests/diagnose_keychain_truth.rs
    // swap the OS keychain for a provider they control, since tests may never touch the user's real keychain.
    pub fn with_provider(
        service: impl Into<String>,
        account: impl Into<String>,
        fallback_path: PathBuf,
        provider: Arc<dyn KeyringProvider>,
    ) -> Self {
        Self {
            service: service.into(),
            account: account.into(),
            fallback_path,
            format: ValueFormat::GatewayDocument,
            degraded: AtomicBool::new(false),
            real_reads: AtomicUsize::new(0),
            cache: Mutex::new(SecretCache::Unloaded),
            last_op: Mutex::new(SecretLastOp::NotYetAccessed),
            provider: SecretProvider::Keyring(provider),
        }
    }

    pub fn fallback_path(&self) -> &Path {
        &self.fallback_path
    }

    fn record_op(&self, op: SecretLastOp) {
        let mut guard = self
            .last_op
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = op;
    }

    fn record_failure(&self, op: &str, err: &AppError) {
        self.record_op(SecretLastOp::Failed {
            op: op.to_string(),
            error_code: err.code().to_string(),
            detail: err.to_string(),
        });
    }

    /// Parses a stored value into the slot document, logging and recording a value that is
    /// left untouched because it cannot be read.
    fn parse_document(&self, raw: &str, legacy_origin: &str, source: &str) -> AppResult<Decoded> {
        match GatewayDocument::parse(raw, legacy_origin) {
            Ok(decoded) => Ok(decoded),
            Err(err) => {
                tracing::error!(code = %err.code(), source, "{err}");
                self.record_failure("read", &err);
                Err(err)
            }
        }
    }

    /// The key this store hands out, taken from a cached value.
    fn key_of(&self, content: Option<&Secret>) -> AppResult<Option<String>> {
        let Some(content) = content.map(Secret::expose) else {
            return Ok(None);
        };
        match self.format {
            ValueFormat::Raw => Ok(Some(content.to_string())),
            ValueFormat::GatewayDocument => Ok(GatewayDocument::parse(content, GATEWAY_ORIGIN)?
                .document
                .api_key(GATEWAY_ORIGIN)),
        }
    }

    /// Reads the fallback file as stored, normalising a slot document to its canonical form. A
    /// pre-slot value in the fallback file belongs to this build (it lives in its own data dir)
    /// and the file is rewritten as a document once; if that rewrite fails the file keeps the
    /// value it had and this read still uses it.
    fn read_file_content(&self) -> AppResult<Option<Secret>> {
        let Some(raw) = self.read_fallback_file()? else {
            return Ok(None);
        };
        match self.format {
            ValueFormat::Raw => Ok(Some(Secret::new(raw))),
            ValueFormat::GatewayDocument => {
                let parsed = self.parse_document(&raw, GATEWAY_ORIGIN, "fallback file")?;
                if parsed.document.is_empty() {
                    return Ok(None);
                }
                let content = Secret::new(parsed.document.encode());
                if parsed.legacy {
                    if let Err(err) = self.write_fallback_file(content.expose()) {
                        tracing::warn!(
                            code = %err.code(),
                            error = %err,
                            "Could not rewrite the pre-slot fallback secret file as a slot document; it was left unchanged"
                        );
                    }
                }
                Ok(Some(content))
            }
        }
    }

    fn load_from_provider_once(
        &self,
        provider: &Arc<dyn KeyringProvider>,
    ) -> AppResult<Option<Secret>> {
        let prev = self.real_reads.fetch_add(1, Ordering::SeqCst);
        if prev > 0 {
            #[allow(unreachable_code)]
            return Err(kernel::bug!(
                "STO-017",
                "run=none conversation=none: keychain store attempted real provider read more than once (count={})",
                prev + 1
            ));
        }

        let stored = match provider.get_password(&self.service, &self.account) {
            Ok(stored) => stored,
            Err(err) => {
                self.degraded.store(true, Ordering::Relaxed);
                self.record_op(SecretLastOp::Failed {
                    op: "read".to_string(),
                    error_code: "STO-010".to_string(),
                    detail: format!(
                        "OS keychain read failed ({err}); fell back to local 0600 secret file"
                    ),
                });
                tracing::warn!(
                    code = "STO-010",
                    error = %err,
                    fallback = %self.fallback_path.display(),
                    "OS keychain unavailable; falling back to local 0600 secret file"
                );
                return self.read_file_content();
            }
        };

        // A value saved before slots existed can only be the official gateway's key (GW-01).
        let mut parsed = match stored.as_deref() {
            Some(raw) => self.parse_document(raw, OFFICIAL_GATEWAY_ORIGIN, "keychain")?,
            None => Decoded {
                document: GatewayDocument::empty(),
                legacy: false,
            },
        };
        // Keychain is healthy; a fallback file left by a degraded run is folded into the entry
        // (slot by slot) and removed once the entry is written.
        let fallback = match self.read_fallback_file()? {
            Some(raw) => Some(
                self.parse_document(&raw, GATEWAY_ORIGIN, "fallback file")?
                    .document,
            ),
            None => None,
        };
        if let Some(fallback) = &fallback {
            parsed.document.absorb_fallback(fallback, GATEWAY_ORIGIN);
        }
        let content = (!parsed.document.is_empty()).then(|| Secret::new(parsed.document.encode()));
        if !parsed.legacy && fallback.is_none() {
            self.degraded.store(false, Ordering::Relaxed);
            self.record_op(SecretLastOp::Succeeded {
                op: "read".to_string(),
                backend: "os_keychain".to_string(),
            });
            return Ok(content);
        }

        let written = match &content {
            Some(value) => provider.set_password(&self.service, &self.account, value.expose()),
            None => provider.delete_password(&self.service, &self.account),
        };
        match written {
            Ok(()) => {
                self.degraded.store(false, Ordering::Relaxed);
                self.record_op(SecretLastOp::Succeeded {
                    op: "write".to_string(),
                    backend: "os_keychain".to_string(),
                });
                if fallback.is_some() {
                    if let Err(err) = self.remove_fallback_file() {
                        tracing::warn!(
                            code = "STO-014",
                            error = %err,
                            "Moved the fallback secret into the OS keychain entry but failed to remove the fallback file"
                        );
                    }
                }
            }
            Err(err) => {
                // The stored value and any fallback file stay as they are; this run uses what
                // was read.
                self.degraded.store(true, Ordering::Relaxed);
                self.record_op(SecretLastOp::Failed {
                    op: "write".to_string(),
                    error_code: "STO-010".to_string(),
                    detail: format!(
                        "OS keychain write failed ({err}) while updating the saved key entry; it was left unchanged"
                    ),
                });
                tracing::warn!(
                    code = "STO-010",
                    error = %err,
                    fallback = %self.fallback_path.display(),
                    "OS keychain write failed while updating the saved key entry; continuing with the value read"
                );
            }
        }
        Ok(content)
    }

    /// Writes a whole entry value (`None` removes it) to the keychain, or to the `0600` file
    /// when the keychain refuses it, and caches it.
    fn store_in_keychain(
        &self,
        guard: &mut SecretCache,
        provider: &Arc<dyn KeyringProvider>,
        op: &str,
        content: Option<Secret>,
    ) -> AppResult<()> {
        let written = match &content {
            Some(value) => provider.set_password(&self.service, &self.account, value.expose()),
            None => provider.delete_password(&self.service, &self.account),
        };
        match written {
            Ok(()) => {
                self.degraded.store(false, Ordering::Relaxed);
                self.record_op(SecretLastOp::Succeeded {
                    op: op.to_string(),
                    backend: "os_keychain".to_string(),
                });
                if let Err(err) = self.remove_fallback_file() {
                    tracing::warn!(
                        code = "STO-014",
                        error = %err,
                        "Stored the key entry in the OS keychain but failed to remove the old fallback file"
                    );
                }
            }
            Err(err) => {
                self.degraded.store(true, Ordering::Relaxed);
                self.record_op(SecretLastOp::Failed {
                    op: op.to_string(),
                    error_code: "STO-010".to_string(),
                    detail: format!(
                        "OS keychain {op} failed ({err}); updated the local 0600 fallback file"
                    ),
                });
                tracing::warn!(
                    code = "STO-010",
                    error = %err,
                    fallback = %self.fallback_path.display(),
                    "OS keychain unavailable; updating the local 0600 fallback file"
                );
                match &content {
                    Some(value) => self.write_fallback_file(value.expose())?,
                    None => self.remove_fallback_file()?,
                }
            }
        }
        *guard = SecretCache::Loaded(content);
        Ok(())
    }

    /// Sets (`Some`) or clears (`None`) this store's key, keeping every other slot.
    fn update_key(&self, key: Option<&str>) -> AppResult<()> {
        let op = if key.is_some() { "write" } else { "delete" };
        match &self.provider {
            SecretProvider::File => {
                let res = self.update_file(key);
                match &res {
                    Ok(content) => {
                        let mut guard = self
                            .cache
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        *guard = SecretCache::Loaded(content.clone());
                        self.record_op(SecretLastOp::Succeeded {
                            op: op.to_string(),
                            backend: "file_0600".to_string(),
                        });
                    }
                    Err(err) => self.record_failure(op, err),
                }
                res.map(|_| ())
            }
            SecretProvider::Keyring(provider) => {
                let mut guard = self
                    .cache
                    .lock()
                    .map_err(|e| AppError::Storage(format!("Secret cache mutex poisoned: {e}")))?;
                let current = self.loaded(&mut guard, provider)?;
                let mut document = match current {
                    Some(content) => {
                        GatewayDocument::parse(content.expose(), GATEWAY_ORIGIN)?.document
                    }
                    None => GatewayDocument::empty(),
                };
                document.set_api_key(GATEWAY_ORIGIN, key);
                let content = (!document.is_empty()).then(|| Secret::new(document.encode()));
                self.store_in_keychain(&mut guard, provider, op, content)
            }
        }
    }

    /// File backend write: the new file content, or `None` when the file was removed. The
    /// document last read or written by this store is the base, so a file that can no longer be
    /// replaced is reported as the write failure it is.
    fn update_file(&self, key: Option<&str>) -> AppResult<Option<Secret>> {
        let content = match self.format {
            ValueFormat::Raw => key.map(Secret::new),
            ValueFormat::GatewayDocument => {
                let cached = match &*self
                    .cache
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                {
                    SecretCache::Loaded(content) => Some(content.clone()),
                    SecretCache::Unloaded | SecretCache::Unreadable { .. } => None,
                };
                let current = match cached {
                    Some(content) => content,
                    None => self.read_file_content()?,
                };
                let mut document = match current {
                    Some(content) => {
                        GatewayDocument::parse(content.expose(), GATEWAY_ORIGIN)?.document
                    }
                    None => GatewayDocument::empty(),
                };
                document.set_api_key(GATEWAY_ORIGIN, key);
                (!document.is_empty()).then(|| Secret::new(document.encode()))
            }
        };
        match &content {
            Some(value) => self.write_fallback_file(value.expose())?,
            None => self.remove_fallback_file()?,
        }
        Ok(content)
    }

    /// The cached entry value, reading the keychain the first (and only) time it is needed.
    fn loaded(
        &self,
        guard: &mut SecretCache,
        provider: &Arc<dyn KeyringProvider>,
    ) -> AppResult<Option<Secret>> {
        match &*guard {
            SecretCache::Loaded(content) => Ok(content.clone()),
            SecretCache::Unreadable { code, detail } => Err(AppError::coded(
                code.clone(),
                ErrorClass::UserFixable,
                detail.clone(),
            )),
            SecretCache::Unloaded => match self.load_from_provider_once(provider) {
                Ok(content) => {
                    *guard = SecretCache::Loaded(content.clone());
                    Ok(content)
                }
                Err(err) => {
                    // The keychain is read once per store; later calls report the same failure.
                    *guard = SecretCache::Unreadable {
                        code: err.code().to_string(),
                        detail: err.detail().to_string(),
                    };
                    Err(err)
                }
            },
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

    /// Replaces the fallback file whole: the value goes to a fresh `0600` sibling
    /// (`<name>.tmp`, created exclusively so no existing file or link is followed), is synced,
    /// and is renamed over the file. A crash leaves the old file or the new one, never a
    /// truncated mix, and a link at the path is replaced rather than written through.
    fn write_fallback_file(&self, key: &str) -> AppResult<()> {
        let write_error = |what: &str, err: std::io::Error| {
            AppError::coded(
                "STO-013",
                ErrorClass::UserFixable,
                format!(
                    "Failed to {what} local secret fallback file '{}'",
                    self.fallback_path.display()
                ),
            )
            .with_cause(err.to_string())
        };
        if let Some(parent) = self.fallback_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let mut tmp_path = self.fallback_path.clone().into_os_string();
        tmp_path.push(".tmp");
        let tmp_path = PathBuf::from(tmp_path);
        match fs::remove_file(&tmp_path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(write_error("clear the temporary copy of the", err)),
        }

        let mut opts = OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let written = opts
            .open(&tmp_path)
            .map_err(|err| write_error("create", err))
            .and_then(|mut file| {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))
                        .map_err(|err| write_error("tighten permissions on", err))?;
                }
                file.write_all(key.as_bytes())
                    .and_then(|()| file.sync_all())
                    .map_err(|err| write_error("write", err))
            })
            .and_then(|()| {
                fs::rename(&tmp_path, &self.fallback_path)
                    .map_err(|err| write_error("replace", err))
            });
        if written.is_err() {
            match fs::remove_file(&tmp_path) {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => tracing::warn!(
                    code = "STO-014",
                    error = %err,
                    path = %tmp_path.display(),
                    "Failed to remove the temporary copy of the secret fallback file"
                ),
            }
        }
        written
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
            SecretProvider::File => {
                let res = self.read_file_content();
                return match res {
                    Ok(content) => {
                        let key = self.key_of(content.as_ref())?;
                        let mut guard = self
                            .cache
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        *guard = SecretCache::Loaded(content);
                        self.record_op(SecretLastOp::Succeeded {
                            op: "read".to_string(),
                            backend: "file_0600".to_string(),
                        });
                        Ok(key)
                    }
                    Err(err) => {
                        self.record_failure("read", &err);
                        Err(err)
                    }
                };
            }
            SecretProvider::Keyring(provider) => provider,
        };
        let mut guard = self
            .cache
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret cache mutex poisoned: {e}")))?;
        let content = self.loaded(&mut guard, provider)?;
        self.key_of(content.as_ref())
    }

    fn get_cached_api_key(&self) -> Option<String> {
        let content = match &*self
            .cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
        {
            SecretCache::Loaded(content) => content.clone(),
            SecretCache::Unloaded | SecretCache::Unreadable { .. } => None,
        };
        // Cached values were already parsed once, so this cannot fail.
        self.key_of(content.as_ref()).ok().flatten()
    }

    fn set_api_key(&self, key: &str) -> AppResult<()> {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return self.delete_api_key();
        }
        self.update_key(Some(trimmed))
    }

    fn delete_api_key(&self) -> AppResult<()> {
        self.update_key(None)
    }

    fn is_degraded(&self) -> bool {
        self.degraded.load(Ordering::Relaxed)
    }

    fn last_op(&self) -> SecretLastOp {
        self.last_op
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

#[cfg(test)]
#[path = "secrets_tests.rs"]
mod tests;

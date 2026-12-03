// 职责：管理应用唯一的系统钥匙串条目（`ai.noexp.workspace` / `gateway_api_key`）及 `0600` 降级文件，按网关分槽单调代际安全合并（CE-04）。
// 边界与依赖：依赖 `keyring`、`kernel`、`crate::secret_document` 与子模块 `secret_file`/`secret_backend`/`secret_memory`。
// 核心不变量/约束：单进程最多读取真实系统钥匙串主条目 1 次（测试模式 0 次）；`update_slot` 与启动加载均先合并降级文件与缓存的高代际记录再写回，绝不抹除降级登录态或复活已吊销令牌。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kernel::{AppError, AppResult, ErrorClass, Secret, GATEWAY_ORIGIN, OFFICIAL_GATEWAY_ORIGIN};

use crate::secret_document::{
    Decoded, GatewayDocument, GatewaySignIn, GatewaySlot, SlotRecord, NEWER_DOCUMENT_CODE,
    UNREADABLE_DOCUMENT_CODE,
};
pub use crate::secret_memory::MemorySecretStore;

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
    /// This build's NOEXP account sign-in, kept in the same entry as the key (ACCT-SIGNIN-01).
    fn get_sign_in(&self) -> AppResult<Option<GatewaySignIn>>;
    /// Saves this build's sign-in next to its key. An error means it is in neither the keychain
    /// nor the `0600` fallback file.
    fn set_sign_in(&self, sign_in: &GatewaySignIn) -> AppResult<()>;
    fn ensure_device_id(&self) -> AppResult<String>;
    fn set_app_key(&self, key: &Secret) -> AppResult<()>;
    fn key_source(&self) -> AppResult<Option<String>>;
    /// Removes OAuth and optionally the App Key atomically; never removes a manual key.
    fn clear_account(&self, clear_app_key: bool) -> AppResult<()>;
    fn is_degraded(&self) -> bool;
    /// Returns the recorded outcome of the last real read/write/delete without extra I/O.
    fn last_op(&self) -> SecretLastOp;
}

/// Low-level OS keychain provider, abstracted for deterministic fallback testing.
pub trait KeyringProvider: Send + Sync {
    fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, String>;
    /// Reads the entry again right before it is replaced. The official and gray builds keep
    /// separate data and instance locks but share the single entry and can run at the same
    /// time, so a write starts from what the entry holds now, never from this process's copy.
    /// Not counted by the once-per-process load guard (STO-017), which covers loading reads.
    fn get_password_before_write(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<String>, String> {
        self.get_password(service, account)
    }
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
        let test_mode = kernel::env::TEST_MODE.get()? || cfg!(test);
        match kernel::env::SECRET_BACKEND.get()? {
            Some("file") => Ok(Self::File),
            _ if test_mode => Ok(Self::TestBlockedOsKeychain),
            _ => Ok(Self::OsKeychain),
        }
    }

    /// Resolves the secret backend for non-entrypoint callers (`SqliteStore::open`,
    /// tests, and helpers). Never returns `OsKeychain`: defaults to `File` even
    /// under plain `cargo test` with no environment variables, and maps explicit
    /// `NOEXP_SECRET_BACKEND=os` to `TestBlockedOsKeychain` so any attempt panics.
    pub fn from_non_entrypoint_env() -> AppResult<Self> {
        kernel::env::TEST_MODE.get()?;
        match kernel::env::SECRET_BACKEND.get()? {
            Some("os") => Ok(Self::TestBlockedOsKeychain),
            _ => Ok(Self::File),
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

/// One change to this build's slot.
#[derive(Clone, Copy)]
enum SlotChange<'a> {
    Key(Option<&'a str>),
    SignIn(&'a GatewaySignIn),
    DeviceId(&'a str),
    AppKey(&'a str),
    ClearAccount(bool),
}

impl SlotChange<'_> {
    fn op(self) -> &'static str {
        match self {
            SlotChange::Key(None) | SlotChange::ClearAccount(_) => "delete",
            SlotChange::Key(Some(_))
            | SlotChange::SignIn(_)
            | SlotChange::DeviceId(_)
            | SlotChange::AppKey(_) => "write",
        }
    }

    fn apply(self, document: &mut GatewayDocument, blind_degraded: bool) {
        match self {
            SlotChange::Key(key) => {
                document.set_api_key_with_tombstone(GATEWAY_ORIGIN, key, blind_degraded)
            }
            SlotChange::SignIn(sign_in) => document.set_sign_in(GATEWAY_ORIGIN, Some(sign_in)),
            SlotChange::DeviceId(id) => document.ensure_device_id(GATEWAY_ORIGIN, id),
            SlotChange::AppKey(key) => document.set_app_key(GATEWAY_ORIGIN, key),
            SlotChange::ClearAccount(clear_key) => {
                document.clear_account_with_tombstone(GATEWAY_ORIGIN, clear_key, blind_degraded)
            }
        }
        if blind_degraded {
            document.mark_blind_degraded(GATEWAY_ORIGIN);
        }
    }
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

fn read_entry(entry: &keyring::Entry) -> Result<Option<String>, String> {
    match entry.get_password() {
        Ok(secret) => Ok(Some(secret)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(err) => Err(err.to_string()),
    }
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
        read_entry(&entry)
    }

    fn get_password_before_write(
        &self,
        service: &str,
        account: &str,
    ) -> Result<Option<String>, String> {
        read_entry(&self.entry(service, account)?)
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
    keychain_observed: AtomicBool,
    real_reads: AtomicUsize,
    cache: Mutex<SecretCache>,
    mutation: Mutex<()>,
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
            keychain_observed: AtomicBool::new(false),
            real_reads: AtomicUsize::new(0),
            cache: Mutex::new(SecretCache::Unloaded),
            mutation: Mutex::new(()),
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
            keychain_observed: AtomicBool::new(false),
            real_reads: AtomicUsize::new(0),
            cache: Mutex::new(SecretCache::Unloaded),
            mutation: Mutex::new(()),
            last_op: Mutex::new(SecretLastOp::NotYetAccessed),
            provider: SecretProvider::Keyring(provider),
        }
    }

    pub fn fallback_path(&self) -> &Path {
        &self.fallback_path
    }

    // integration-test-hook: crates/store/tests/ce04_secret_slot_merge.rs inspects typed per-slot generation records.
    pub fn slot_record(&self, origin: &str) -> AppResult<Option<SlotRecord<GatewaySlot>>> {
        Ok(self.gateway_document()?.slot_record(origin))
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

        // A temporary copy left by a run that died mid-write is never the saved value.
        if let Err(err) = self.remove_temporary_copy() {
            tracing::warn!(code = %err.code(), error = %err, "{err}");
        }

        let stored = match provider.get_password(&self.service, &self.account) {
            Ok(stored) => {
                self.keychain_observed.store(true, Ordering::SeqCst);
                stored
            }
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
        // (slot by slot) and removed once the entry is written. A fallback file that cannot be
        // read holds nothing this build can use: it is reported, left as it is, and the
        // keychain entry is used.
        let (fallback, ignored) = match self.fallback_document() {
            Ok(fallback) => (fallback, None),
            Err(err) => {
                tracing::error!(
                    code = %err.code(),
                    error = %err,
                    fallback = %self.fallback_path.display(),
                    "The local 0600 secret fallback file cannot be read; it was left unchanged and the OS keychain entry is used"
                );
                (None, Some(err))
            }
        };
        if let Some(fallback) = &fallback {
            parsed.document.absorb_fallback(fallback, GATEWAY_ORIGIN);
        }
        let content = (!parsed.document.is_empty()).then(|| Secret::new(parsed.document.encode()));
        if !parsed.legacy && fallback.is_none() {
            self.degraded.store(false, Ordering::Relaxed);
            match &ignored {
                Some(err) => self.record_failure("read", err),
                None => self.record_op(SecretLastOp::Succeeded {
                    op: "read".to_string(),
                    backend: "os_keychain".to_string(),
                }),
            }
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
                // The file left behind holds the same slot the entry now holds, so it does
                // not override anything on the next start; the next write removes it again.
                if fallback.is_some() {
                    if let Err(err) = self.remove_fallback_file() {
                        tracing::warn!(
                            code = "STO-014",
                            error = %err,
                            "Moved the fallback secret into the OS keychain entry but failed to remove the fallback file"
                        );
                        self.record_failure("write", &err);
                    }
                }
                if let Some(err) = &ignored {
                    self.record_failure("read", err);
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

    /// Writes the whole entry document (an empty one removes the entry) to the keychain and
    /// caches it. When the keychain refuses it, only this build's slot goes to the `0600` file;
    /// a document without that slot is kept there as a deletion, so the key does not come back
    /// from the keychain on the next start.
    fn store_in_keychain(
        &self,
        guard: &mut SecretCache,
        provider: &Arc<dyn KeyringProvider>,
        op: &str,
        document: GatewayDocument,
    ) -> AppResult<()> {
        let content = (!document.is_empty()).then(|| Secret::new(document.encode()));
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
                if let Err(err) = self.retire_fallback_file() {
                    // The entry holds the change, but the file left behind would bring the old
                    // slot back on the next start: the change is not reported as done.
                    *guard = SecretCache::Loaded(content);
                    self.degraded.store(true, Ordering::Relaxed);
                    self.record_failure(op, &err);
                    return Err(err);
                }
            }
            Err(err) => {
                self.record_degraded(
                    op,
                    format!("OS keychain {op} failed ({err}); updated this build's slot in the local 0600 fallback file"),
                );
                self.write_own_slot_fallback(&document)?;
            }
        }
        *guard = SecretCache::Loaded(content);
        Ok(())
    }

    /// The fallback file as a slot document, `None` when there is none.
    fn fallback_document(&self) -> AppResult<Option<GatewayDocument>> {
        match self.read_fallback_file()? {
            Some(raw) => Ok(Some(
                self.parse_document(&raw, GATEWAY_ORIGIN, "fallback file")?
                    .document,
            )),
            None => Ok(None),
        }
    }

    /// Removes the fallback file after the keychain entry was written. Failing to remove a file
    /// that is still a readable slot document is an error: it is folded over the entry on the
    /// next start. A path that holds no readable document (a directory, unreadable bytes) is
    /// never folded in, so failing to remove it is only logged.
    fn retire_fallback_file(&self) -> AppResult<()> {
        let Err(err) = self.remove_fallback_file() else {
            return Ok(());
        };
        let still_folded_in = matches!(
            self.read_fallback_file()
                .map(|raw| raw.map(|raw| GatewayDocument::parse(&raw, GATEWAY_ORIGIN).is_ok())),
            Ok(Some(true))
        );
        if still_folded_in {
            tracing::error!(
                code = "STO-014",
                error = %err,
                fallback = %self.fallback_path.display(),
                "Stored the key entry in the OS keychain but the old fallback file could not be removed and would replace it on the next start"
            );
            return Err(err);
        }
        tracing::warn!(
            code = "STO-014",
            error = %err,
            fallback = %self.fallback_path.display(),
            "Stored the key entry in the OS keychain; the unreadable fallback path could not be removed and is ignored"
        );
        Ok(())
    }

    fn record_degraded(&self, op: &str, detail: String) {
        self.degraded.store(true, Ordering::Relaxed);
        tracing::warn!(
            code = "STO-010",
            fallback = %self.fallback_path.display(),
            "{detail}"
        );
        self.record_op(SecretLastOp::Failed {
            op: op.to_string(),
            error_code: "STO-010".to_string(),
            detail,
        });
    }

    /// Writes this build's slot of `document` (or a document without it) to the fallback file.
    fn write_own_slot_fallback(&self, document: &GatewayDocument) -> AppResult<()> {
        self.write_fallback_file(&document.only_slot(GATEWAY_ORIGIN).encode())
    }

    /// Changes this build's slot, keeping every other slot.
    fn update_slot(&self, change: SlotChange<'_>) -> AppResult<()> {
        let _mutation = self
            .mutation
            .lock()
            .map_err(|_| AppError::Storage("Secret mutation mutex poisoned".into()))?;
        let op = change.op();
        match &self.provider {
            SecretProvider::File => {
                let res = self.update_file(change);
                let mut guard = self
                    .cache
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                match &res {
                    Ok(content) => {
                        *guard = SecretCache::Loaded(content.clone());
                        self.record_op(SecretLastOp::Succeeded {
                            op: op.to_string(),
                            backend: "file_0600".to_string(),
                        });
                    }
                    Err(err) => {
                        self.mark_if_unreadable(&mut guard, err);
                        self.record_failure(op, err);
                    }
                }
                res.map(|_| ())
            }
            SecretProvider::Keyring(provider) => {
                let mut guard = self
                    .cache
                    .lock()
                    .map_err(|e| AppError::Storage(format!("Secret cache mutex poisoned: {e}")))?;
                // An entry already known to be newer or unreadable is never replaced.
                let cached = self.loaded(&mut guard, provider)?;
                match provider.get_password_before_write(&self.service, &self.account) {
                    Ok(stored) => {
                        self.keychain_observed.store(true, Ordering::SeqCst);
                        let mut document = match stored.as_deref() {
                            Some(raw) => {
                                match self.parse_document(raw, OFFICIAL_GATEWAY_ORIGIN, "keychain")
                                {
                                    Ok(decoded) => decoded.document,
                                    Err(err) => {
                                        self.mark_if_unreadable(&mut guard, &err);
                                        return Err(err);
                                    }
                                }
                            }
                            None => GatewayDocument::empty(),
                        };
                        if let Some(content) = &cached {
                            let cached_doc =
                                GatewayDocument::parse(content.expose(), GATEWAY_ORIGIN)?.document;
                            document.merge_slot_from(&cached_doc, GATEWAY_ORIGIN, false);
                        }
                        match self.fallback_document() {
                            Ok(Some(fallback)) => {
                                document.absorb_fallback(&fallback, GATEWAY_ORIGIN);
                            }
                            Ok(None) => {}
                            Err(err) => {
                                tracing::error!(
                                    code = %err.code(),
                                    error = %err,
                                    fallback = %self.fallback_path.display(),
                                    "The local 0600 secret fallback file cannot be read before keychain write; it was ignored"
                                );
                            }
                        }
                        change.apply(&mut document, false);
                        self.store_in_keychain(&mut guard, provider, op, document)
                    }
                    Err(err) => {
                        // What the entry holds is unknown, so it is neither replaced nor
                        // deleted: the change goes only to this build's fallback file.
                        let mut document = match cached {
                            Some(content) => {
                                GatewayDocument::parse(content.expose(), GATEWAY_ORIGIN)?.document
                            }
                            None => GatewayDocument::empty(),
                        };
                        if !self.fallback_path.is_dir() {
                            match self.fallback_document() {
                                Ok(Some(fallback)) => {
                                    document.absorb_fallback(&fallback, GATEWAY_ORIGIN);
                                }
                                Ok(None) => {}
                                Err(fb_err) => {
                                    self.mark_if_unreadable(&mut guard, &fb_err);
                                    self.record_failure(op, &fb_err);
                                    return Err(fb_err);
                                }
                            }
                        }
                        let blind = !self.keychain_observed.load(Ordering::SeqCst);
                        change.apply(&mut document, blind);
                        self.record_degraded(
                            op,
                            format!("OS keychain read before {op} failed ({err}); the keychain entry was left unchanged and this build's slot was saved to the local 0600 fallback file"),
                        );
                        if let Err(err) = self.write_own_slot_fallback(&document) {
                            self.record_failure(op, &err);
                            return Err(err);
                        }
                        let own = document.only_slot(GATEWAY_ORIGIN);
                        *guard = SecretCache::Loaded(
                            (!own.is_empty()).then(|| Secret::new(own.encode())),
                        );
                        Ok(())
                    }
                }
            }
        }
    }

    /// Remembers that the stored document is newer or unreadable, so later reads and writes
    /// report it instead of using an older copy.
    fn mark_if_unreadable(&self, guard: &mut SecretCache, err: &AppError) {
        if matches!(err.code(), NEWER_DOCUMENT_CODE | UNREADABLE_DOCUMENT_CODE) {
            *guard = SecretCache::Unreadable {
                code: err.code().to_string(),
                detail: err.detail().to_string(),
            };
        }
    }

    /// File backend write: the new file content, or `None` when the file was removed. The file
    /// is read again first, so a newer (STO-025) or unreadable (STO-026) document written since
    /// is reported and left as is. A directory in the file's place holds no document; replacing
    /// it fails and is reported as the write failure (STO-013).
    fn update_file(&self, change: SlotChange<'_>) -> AppResult<Option<Secret>> {
        let content = match (self.format, change) {
            (ValueFormat::Raw, SlotChange::Key(key)) => key.map(Secret::new),
            (ValueFormat::Raw, _) => return Err(not_a_gateway_entry()),
            (ValueFormat::GatewayDocument, _) => {
                let current = if self.fallback_path.is_dir() {
                    None
                } else {
                    self.read_file_content()?
                };
                let mut document = match current {
                    Some(content) => {
                        GatewayDocument::parse(content.expose(), GATEWAY_ORIGIN)?.document
                    }
                    None => GatewayDocument::empty(),
                };
                change.apply(&mut document, false);
                (!document.is_empty()).then(|| Secret::new(document.encode()))
            }
        };
        match &content {
            Some(value) => self.write_fallback_file(value.expose())?,
            None => self.remove_fallback_file()?,
        }
        Ok(content)
    }

    /// The stored entry value: read from the file each time for the file backend, from the
    /// keychain once (then the cache) for the keychain backend.
    fn read_content(&self) -> AppResult<Option<Secret>> {
        let provider = match &self.provider {
            SecretProvider::File => {
                let res = self.read_file_content();
                return match res {
                    Ok(content) => {
                        let mut guard = self
                            .cache
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        *guard = SecretCache::Loaded(content.clone());
                        self.record_op(SecretLastOp::Succeeded {
                            op: "read".to_string(),
                            backend: "file_0600".to_string(),
                        });
                        Ok(content)
                    }
                    Err(err) => {
                        let mut guard = self
                            .cache
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        self.mark_if_unreadable(&mut guard, &err);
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
        self.loaded(&mut guard, provider)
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
}

#[path = "secret_backend.rs"]
mod backend;

/// A sign-in asked of a store that holds one raw secret (a palace key file) is a defect.
fn not_a_gateway_entry() -> AppError {
    kernel::bug!(
        "STO-027",
        "run=none conversation=none: a NOEXP sign-in was asked of a raw secret file"
    )
}

#[path = "secret_file.rs"]
mod file;

#[cfg(test)]
#[path = "secrets_tests.rs"]
mod tests;

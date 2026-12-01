use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use kernel::{AppError, AppResult, ErrorClass};

use crate::instance_lock::InstanceLock;

pub const KEYRING_SERVICE: &str = "ai.noexp.workspace";
pub const DEFAULT_KEYRING_ACCOUNT: &str = "gateway_api_key";
pub const FALLBACK_SECRET_FILE_NAME: &str = ".noexp_secret";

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

enum SecretBackendConfig {
    Os { test_mode: bool },
    File,
}

impl SecretBackendConfig {
    fn from_env() -> AppResult<Self> {
        let test_mode = match std::env::var("NOEXP_TEST_MODE") {
            Ok(value) if value == "1" => true,
            Ok(value) if value == "0" => cfg!(test),
            Err(std::env::VarError::NotPresent) => cfg!(test),
            Ok(_) | Err(std::env::VarError::NotUnicode(_)) => {
                return Err(AppError::coded(
                    "STO-016",
                    ErrorClass::UserFixable,
                    "NOEXP_TEST_MODE must be 0 or 1",
                ));
            }
        };
        match std::env::var("NOEXP_SECRET_BACKEND") {
            Ok(value) if value == "file" => Ok(Self::File),
            Ok(value) if value == "os" => Ok(Self::Os { test_mode }),
            Err(std::env::VarError::NotPresent) => Ok(Self::Os { test_mode }),
            Ok(_) | Err(std::env::VarError::NotUnicode(_)) => Err(AppError::coded(
                "STO-016",
                ErrorClass::UserFixable,
                "NOEXP_SECRET_BACKEND must be os or file",
            )),
        }
    }
}

enum SecretProvider {
    Keyring(Arc<dyn KeyringProvider>),
    File,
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

/// OS keychain secret store with explicit `0600` local-file degradation when the
/// platform keychain service is unavailable (Rule 15 + S-04).
pub struct KeyringSecretStore {
    service: String,
    account: String,
    fallback_path: PathBuf,
    degraded: AtomicBool,
    provider: SecretProvider,
}

impl KeyringSecretStore {
    pub fn for_db_path(db_path: &Path) -> AppResult<Self> {
        let config = SecretBackendConfig::from_env()?;
        let data_dir = db_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        match config {
            SecretBackendConfig::Os { test_mode } => Ok(Self::with_provider(
                KEYRING_SERVICE,
                derive_account_name(data_dir),
                data_dir.join(FALLBACK_SECRET_FILE_NAME),
                Arc::new(OsKeyringProvider { test_mode }),
            )),
            SecretBackendConfig::File => {
                tracing::warn!(
                    code = "STO-010",
                    "Configured local 0600 secret file backend; keychain_degraded=true"
                );
                Ok(Self {
                    service: KEYRING_SERVICE.into(),
                    account: DEFAULT_KEYRING_ACCOUNT.into(),
                    fallback_path: data_dir.join(FALLBACK_SECRET_FILE_NAME),
                    degraded: AtomicBool::new(true),
                    provider: SecretProvider::File,
                })
            }
        }
    }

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
            degraded: AtomicBool::new(false),
            provider: SecretProvider::Keyring(provider),
        }
    }

    pub fn fallback_path(&self) -> &Path {
        &self.fallback_path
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

    fn set_api_key(&self, key: &str) -> AppResult<()> {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return self.delete_api_key();
        }
        let provider = match &self.provider {
            SecretProvider::File => return self.write_fallback_file(trimmed),
            SecretProvider::Keyring(provider) => provider,
        };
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
                self.write_fallback_file(trimmed)
            }
        }
    }

    fn delete_api_key(&self) -> AppResult<()> {
        let provider = match &self.provider {
            SecretProvider::File => return self.remove_fallback_file(),
            SecretProvider::Keyring(provider) => provider,
        };
        if let Err(err) = provider.delete_password(&self.service, &self.account) {
            self.degraded.store(true, Ordering::Relaxed);
            tracing::warn!(
                code = "STO-010",
                error = %err,
                "OS keychain unavailable while deleting API key; clearing fallback file"
            );
        }
        self.remove_fallback_file()
    }

    fn is_degraded(&self) -> bool {
        self.degraded.load(Ordering::Relaxed)
    }
}

/// Strips Windows extended-length verbatim path prefixes (`\\?\` and `\\?\UNC\`) so
/// `fs::canonicalize` paths hash identically across platforms and first/second launches.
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

fn derive_account_name(data_dir: &Path) -> String {
    let default_dir = InstanceLock::default_data_dir();
    if data_dir == default_dir {
        return DEFAULT_KEYRING_ACCOUNT.to_string();
    }
    // Create the directory before canonicalize so first-launch (dir missing) and second-launch
    // (dir present) resolve to the exact same canonical path and never drift keychain account IDs.
    if !data_dir.exists() {
        if let Err(err) = fs::create_dir_all(data_dir) {
            tracing::debug!(
                code = "STO-015",
                dir = %data_dir.display(),
                error = %err,
                "Best-effort data_dir creation before keychain account canonicalization failed"
            );
        }
    }
    let canonical = fs::canonicalize(data_dir)
        .unwrap_or_else(|_| data_dir.to_path_buf())
        .to_string_lossy()
        .to_string();
    let normalized = normalize_path_for_account_hash(&canonical);
    let hash = fnv1a_64(normalized.as_bytes());
    format!("{DEFAULT_KEYRING_ACCOUNT}:{hash:016x}")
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
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn keychain_account_hash_is_stable_across_first_launch_and_strips_windows_verbatim_prefix() {
        let root = tempdir().expect("tempdir");
        let fresh_dir = root.path().join("first-launch-nested").join("workspace");
        assert!(!fresh_dir.exists());

        // First call (before dir existed) creates dir and derives canonical hash.
        let first_account = derive_account_name(&fresh_dir);
        assert!(fresh_dir.exists());

        // Second call (after dir already exists) must produce the exact same account ID.
        let second_account = derive_account_name(&fresh_dir);
        assert_eq!(first_account, second_account);

        // Windows verbatim `\\?\` prefix stripping keeps hash identical to standard path.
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

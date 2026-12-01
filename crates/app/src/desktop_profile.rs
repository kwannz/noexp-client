use crate::AppContext;
use kernel::{AppError, AppResult};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use store::{InstanceLock, SecretBackendMode, DEFAULT_DB_FILE_NAME};

/// Selects the data, lock, migration and secret storage policy for native startup.
pub struct DesktopProfile {
    root: PathBuf,
    isolated: bool,
}

impl DesktopProfile {
    pub fn resolve(
        override_dir: Option<OsString>,
        system_dir: impl FnOnce() -> AppResult<PathBuf>,
    ) -> AppResult<Self> {
        match override_dir {
            Some(raw) => {
                let path = PathBuf::from(raw);
                if !path.is_absolute() {
                    return Err(AppError::InvalidInput(
                        "NOEXP_DATA_DIR must be an absolute directory".into(),
                    ));
                }
                Ok(Self {
                    root: path,
                    isolated: true,
                })
            }
            None => Ok(Self {
                root: system_dir()?,
                isolated: false,
            }),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn open(
        self,
        system_secret_mode: impl FnOnce() -> AppResult<SecretBackendMode>,
    ) -> AppResult<(InstanceLock, AppContext)> {
        let lock = InstanceLock::acquire_in_dir(self.root())?;
        let db = self.root().join(DEFAULT_DB_FILE_NAME);
        let ctx = if self.isolated {
            let driver = drivers::computer::AgentDesktopDriver::default()
                .with_state_root(self.root.join("agent-desktop"));
            AppContext::open_with_computer(
                db,
                SecretBackendMode::File,
                Some(std::sync::Arc::new(driver)),
            )?
        } else {
            InstanceLock::migrate_default_legacy_data_if_needed(&self.root)?;
            AppContext::open_desktop(db, system_secret_mode()?)?
        };
        Ok((lock, ctx))
    }
}

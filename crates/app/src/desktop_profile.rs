//! 职责：选择桌面应用的数据目录、凭据后端与实例锁。
//! 边界与依赖：组合 AppContext、store 实例锁和隔离电脑驱动目录，不直接读写凭据。
//! 核心不变量：系统目录与隔离目录均先验证配置，再取得同目录唯一实例锁。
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
                    return Err(AppError::InvalidInput(format!(
                        "{} must be an absolute directory",
                        kernel::env::DATA_DIR.name
                    )));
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
        secret_mode: impl FnOnce() -> AppResult<SecretBackendMode>,
    ) -> AppResult<(InstanceLock, AppContext)> {
        let secret_mode = secret_mode()?;
        let lock = InstanceLock::acquire_in_dir(self.root())?;
        let db = self.root().join(DEFAULT_DB_FILE_NAME);
        let ctx = if self.isolated {
            let driver = drivers::computer::CuaDriver::default()
                .with_state_root(self.root.join("cua-driver"));
            AppContext::open_with_computer(db, secret_mode, Some(std::sync::Arc::new(driver)))?
        } else {
            AppContext::open_desktop(db, secret_mode)?
        };
        Ok((lock, ctx))
    }
}

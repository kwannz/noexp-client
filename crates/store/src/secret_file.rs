//! The `0600` fallback file of the single keychain entry (and of each palace key, ADR-017):
//! read, replaced whole through a temporary copy, and removed together with that copy.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use kernel::{AppError, AppResult, ErrorClass};

use super::KeyringSecretStore;

impl KeyringSecretStore {
    pub(super) fn read_fallback_file(&self) -> AppResult<Option<String>> {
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
    pub(super) fn write_fallback_file(&self, key: &str) -> AppResult<()> {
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
        let tmp_path = self.temporary_copy_path();
        self.remove_temporary_copy()?;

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

    /// `<fallback>.tmp`, where a new value is written before it replaces the fallback file.
    fn temporary_copy_path(&self) -> PathBuf {
        let mut tmp_path = self.fallback_path.clone().into_os_string();
        tmp_path.push(".tmp");
        PathBuf::from(tmp_path)
    }

    /// Removes a temporary copy left by a write that did not finish (a crash before the rename).
    pub(super) fn remove_temporary_copy(&self) -> AppResult<()> {
        let tmp_path = self.temporary_copy_path();
        match fs::remove_file(&tmp_path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(AppError::coded(
                "STO-014",
                ErrorClass::UserFixable,
                format!(
                    "Failed to remove the temporary copy of the local secret fallback file '{}'",
                    tmp_path.display()
                ),
            )
            .with_cause(err.to_string())),
        }
    }

    /// Removes the fallback file and any temporary copy of it.
    pub(super) fn remove_fallback_file(&self) -> AppResult<()> {
        self.remove_temporary_copy()?;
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

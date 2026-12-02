use std::ffi::OsString;
use std::path::PathBuf;

use crate::error::{AppError, AppResult, ErrorClass};

/// Reads a boolean `NOEXP_*` environment flag. `1`/`true` mean on, `0`/`false` mean off and
/// an unset variable is `None`; any other value is a `CFG-001` error, never a silent off.
pub fn env_flag(name: &str) -> AppResult<Option<bool>> {
    match std::env::var(name) {
        Err(std::env::VarError::NotPresent) => Ok(None),
        Ok(value) if value == "1" || value == "true" => Ok(Some(true)),
        Ok(value) if value == "0" || value == "false" => Ok(Some(false)),
        Ok(_) | Err(std::env::VarError::NotUnicode(_)) => Err(AppError::coded(
            "CFG-001",
            ErrorClass::UserFixable,
            format!("{name} must be 1, 0, true or false"),
        )),
    }
}

/// Whether `NOEXP_TEST_MODE` is on; unset means off.
pub fn test_mode() -> AppResult<bool> {
    Ok(env_flag("NOEXP_TEST_MODE")?.unwrap_or(false))
}

/// The user's home directory on macOS, Linux and Windows: `HOME`, then `USERPROFILE`, trimmed;
/// an unset or blank variable is skipped, and `None` means neither names a directory.
pub fn home_dir() -> Option<PathBuf> {
    home_dir_from([std::env::var_os("HOME"), std::env::var_os("USERPROFILE")])
}

fn home_dir_from(values: [Option<OsString>; 2]) -> Option<PathBuf> {
    values.into_iter().flatten().find_map(|raw| {
        let path = raw
            .to_str()
            .map_or_else(|| PathBuf::from(&raw), |text| PathBuf::from(text.trim()));
        (!path.as_os_str().is_empty()).then_some(path)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_dir_prefers_home_then_userprofile_and_skips_blank_values() {
        let v = |s: &str| Some(OsString::from(s));
        assert_eq!(
            home_dir_from([v(" /home/a "), v(r"C:\Users\b")]),
            Some(PathBuf::from("/home/a"))
        );
        assert_eq!(
            home_dir_from([None, v(r" C:\Users\b ")]),
            Some(PathBuf::from(r"C:\Users\b"))
        );
        assert_eq!(
            home_dir_from([v("  "), v(r"C:\Users\b")]),
            Some(PathBuf::from(r"C:\Users\b"))
        );
        assert_eq!(home_dir_from([v(""), None]), None);
    }
}

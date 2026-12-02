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

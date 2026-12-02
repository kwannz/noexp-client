//! One way to find an external executable (GOV-024).
//!
//! Every tool the drivers launch resolves its binary through `resolve_binary`: an explicit
//! configured path, then the tool's override environment variable, then (unless discovery is
//! disabled or blocked in test mode) the ordered candidate list. PATH entries are expanded by
//! `path_candidates` only.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use kernel::{AppError, AppResult, ErrorClass};

/// How one tool's executable is located and which error codes report a failure.
pub(crate) struct BinarySpec<'a> {
    /// Tool name used in messages, e.g. `agent-desktop`.
    pub tool: &'a str,
    /// Path set in the tool's configuration; when present nothing else is consulted.
    pub explicit: Option<&'a Path>,
    /// Override environment variable, e.g. `AGENT_DESKTOP_BIN`.
    pub env_var: &'a str,
    /// Configuration switch that turns auto-discovery off.
    pub discovery_disabled: bool,
    /// When `Some`, test mode blocks auto-discovery and reports this code.
    pub test_mode_block_code: Option<&'a str>,
    /// Code for an explicit path or override that does not name a file.
    pub invalid_code: &'a str,
    /// Code for "no candidate exists".
    pub not_found_code: &'a str,
    /// What the user can do when nothing is found.
    pub not_found_hint: &'a str,
    /// Ordered auto-discovery candidates.
    pub candidates: Vec<PathBuf>,
}

/// Resolves `spec` against the process environment and `NOEXP_TEST_MODE`.
pub(crate) fn resolve_binary(spec: &BinarySpec<'_>) -> AppResult<PathBuf> {
    let override_value = std::env::var_os(spec.env_var);
    let test_mode = match spec.test_mode_block_code {
        Some(_) => cfg!(test) || kernel::env::TEST_MODE.get()?,
        None => false,
    };
    resolve_binary_with(spec, override_value, test_mode)
}

fn resolve_binary_with(
    spec: &BinarySpec<'_>,
    override_value: Option<OsString>,
    test_mode: bool,
) -> AppResult<PathBuf> {
    let invalid =
        |detail: String| AppError::coded(spec.invalid_code, ErrorClass::UserFixable, detail);
    if let Some(explicit) = spec.explicit {
        if explicit.is_file() {
            return Ok(explicit.to_path_buf());
        }
        return Err(invalid(format!(
            "Configured {} binary does not exist: {}",
            spec.tool,
            explicit.display()
        )));
    }

    if let Some(raw) = override_value {
        let path = match raw.to_str() {
            Some(text) => PathBuf::from(text.trim()),
            None => PathBuf::from(raw),
        };
        if path.as_os_str().is_empty() {
            return Err(invalid(format!(
                "{} is empty; set it to the {} binary path or unset it",
                spec.env_var, spec.tool
            )));
        }
        if path.is_file() {
            return Ok(path);
        }
        return Err(invalid(format!(
            "{} names a {} binary that does not exist: {}",
            spec.env_var,
            spec.tool,
            path.display()
        )));
    }

    let blocked = spec.discovery_disabled || (test_mode && spec.test_mode_block_code.is_some());
    if blocked {
        return Err(AppError::coded(
            spec.test_mode_block_code.unwrap_or(spec.not_found_code),
            ErrorClass::UserFixable,
            format!(
                "{} auto-discovery is disabled in test mode; set {} explicitly",
                spec.tool, spec.env_var
            ),
        ));
    }

    if let Some(found) = spec.candidates.iter().find(|candidate| candidate.is_file()) {
        return Ok(found.clone());
    }
    Err(AppError::coded(
        spec.not_found_code,
        ErrorClass::UserFixable,
        format!("{} binary not found ({})", spec.tool, spec.not_found_hint),
    ))
}

/// Every `dir/name` pair of a `PATH`-style value in search order; empty entries are skipped.
pub(crate) fn path_candidates(path_var: Option<&OsStr>, names: &[&str]) -> Vec<PathBuf> {
    let Some(raw) = path_var else {
        return Vec::new();
    };
    std::env::split_paths(raw)
        .filter(|dir| !dir.as_os_str().is_empty())
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .collect()
}

/// Standard layout for a user-installed CLI: `user_dirs`, then `PATH`, then Homebrew and
/// `/usr/local/bin` on Unix. On Windows `.exe`, `.cmd` and the bare name are tried.
pub(crate) fn user_tool_candidates(
    tool: &str,
    is_windows: bool,
    user_dirs: &[PathBuf],
    path_var: Option<&OsStr>,
) -> Vec<PathBuf> {
    let names: Vec<String> = if is_windows {
        vec![
            format!("{tool}.exe"),
            format!("{tool}.cmd"),
            tool.to_string(),
        ]
    } else {
        vec![tool.to_string()]
    };
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut candidates: Vec<PathBuf> = user_dirs
        .iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .collect();
    candidates.extend(path_candidates(path_var, &names));
    if !is_windows {
        candidates.push(Path::new("/opt/homebrew/bin").join(tool));
        candidates.push(Path::new("/usr/local/bin").join(tool));
    }
    candidates
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::tempdir;

    use super::*;

    fn spec<'a>(explicit: Option<&'a Path>, candidates: Vec<PathBuf>) -> BinarySpec<'a> {
        BinarySpec {
            tool: "demo-tool",
            explicit,
            env_var: "DEMO_TOOL_BIN",
            discovery_disabled: false,
            test_mode_block_code: Some("TST-050"),
            invalid_code: "TST-051",
            not_found_code: "TST-052",
            not_found_hint: "install demo-tool",
            candidates,
        }
    }

    #[test]
    fn resolves_explicit_then_override_then_first_existing_candidate() {
        let root = tempdir().expect("tempdir");
        let explicit = root.path().join("explicit-tool");
        let overridden = root.path().join("override-tool");
        let second = root.path().join("second").join("demo-tool");
        fs::write(&explicit, b"x").unwrap();
        fs::write(&overridden, b"x").unwrap();
        fs::create_dir_all(second.parent().unwrap()).unwrap();
        fs::write(&second, b"x").unwrap();
        let candidates = vec![root.path().join("first").join("demo-tool"), second.clone()];

        let found = resolve_binary_with(
            &spec(Some(&explicit), candidates.clone()),
            Some(overridden.clone().into()),
            false,
        );
        assert_eq!(found.unwrap(), explicit);

        let padded = OsString::from(format!("  {}  ", overridden.display()));
        let found = resolve_binary_with(&spec(None, candidates.clone()), Some(padded), true);
        assert_eq!(
            found.unwrap(),
            overridden,
            "an override wins even in test mode"
        );

        let found = resolve_binary_with(&spec(None, candidates), None, false);
        assert_eq!(found.unwrap(), second);
    }

    #[test]
    fn reports_each_failure_with_its_own_code() {
        let root = tempdir().expect("tempdir");
        let present = root.path().join("demo-tool");
        fs::write(&present, b"x").unwrap();
        let missing = root.path().join("missing");
        let code = |result: AppResult<PathBuf>| result.expect_err("must fail").code().to_string();

        assert_eq!(
            code(resolve_binary_with(
                &spec(Some(&missing), vec![present.clone()]),
                None,
                false
            )),
            "TST-051"
        );
        assert_eq!(
            code(resolve_binary_with(
                &spec(None, vec![present.clone()]),
                Some(missing.into()),
                false
            )),
            "TST-051"
        );
        assert_eq!(
            code(resolve_binary_with(
                &spec(None, vec![present.clone()]),
                Some(" ".into()),
                false
            )),
            "TST-051"
        );
        assert_eq!(
            code(resolve_binary_with(
                &spec(None, vec![present.clone()]),
                None,
                true
            )),
            "TST-050"
        );
        let mut disabled = spec(None, vec![present.clone()]);
        disabled.discovery_disabled = true;
        assert_eq!(code(resolve_binary_with(&disabled, None, false)), "TST-050");
        assert_eq!(
            code(resolve_binary_with(
                &spec(None, vec![root.path().join("none")]),
                None,
                false
            )),
            "TST-052"
        );

        let mut unguarded = spec(None, vec![present.clone()]);
        unguarded.test_mode_block_code = None;
        assert_eq!(
            resolve_binary_with(&unguarded, None, true).unwrap(),
            present,
            "tools without a test-mode guard still discover"
        );
    }

    #[test]
    fn path_candidates_skip_empty_entries_and_keep_order() {
        let root = tempdir().expect("tempdir");
        let a = root.path().join("a");
        let b = root.path().join("b");
        let joined = std::env::join_paths([a.clone(), PathBuf::new(), b.clone()]).unwrap();
        assert_eq!(
            path_candidates(Some(&joined), &["x.exe", "x"]),
            vec![a.join("x.exe"), a.join("x"), b.join("x.exe"), b.join("x")]
        );
        assert!(path_candidates(None, &["x"]).is_empty());
    }

    #[test]
    fn user_tool_candidates_follow_platform_layout() {
        let user = PathBuf::from("user-bin");
        let path_var = OsString::from("tools");
        let windows =
            user_tool_candidates("demo", true, std::slice::from_ref(&user), Some(&path_var));
        assert_eq!(
            windows,
            vec![
                user.join("demo.exe"),
                user.join("demo.cmd"),
                user.join("demo"),
                PathBuf::from("tools").join("demo.exe"),
                PathBuf::from("tools").join("demo.cmd"),
                PathBuf::from("tools").join("demo"),
            ]
        );
        let unix =
            user_tool_candidates("demo", false, std::slice::from_ref(&user), Some(&path_var));
        assert_eq!(
            unix,
            vec![
                user.join("demo"),
                PathBuf::from("tools").join("demo"),
                PathBuf::from("/opt/homebrew/bin/demo"),
                PathBuf::from("/usr/local/bin/demo"),
            ]
        );
    }
}

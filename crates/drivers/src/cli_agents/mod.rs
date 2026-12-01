//! Cross-platform external coding CLI probe (`claude`, `codex`) and `PermissionMode`
//! flag mapping (`crates/drivers/src/cli_agents/mod.rs`).
//!
//! Follows the same deterministic cross-platform `PATH` + standard fallback discovery
//! pattern as `crates/drivers/src/ssh/binary.rs`, and keeps CLI permission mapping pure
//! and KISS without duplicating external agent runtimes.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;

use kernel::{AppError, AppResult, ExternalCliTool, PermissionMode};

const VERSION_PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// Known external coding CLIs probed by `probe_cli_agents`.
pub const EXTERNAL_CLI_NAMES: &[&str] = &["claude", "codex"];

/// Probes `claude` and `codex` on the local machine concurrently, returning availability,
/// resolved binary path, and first-line version output without ever blocking > 3s.
pub async fn probe_cli_agents() -> AppResult<Vec<ExternalCliTool>> {
    let mut results = Vec::with_capacity(EXTERNAL_CLI_NAMES.len());
    let (claude, codex) = tokio::join!(probe_single_cli("claude"), probe_single_cli("codex"));
    results.push(claude);
    results.push(codex);
    Ok(results)
}

async fn probe_single_cli(name: &str) -> ExternalCliTool {
    let path_var = std::env::var_os("PATH");
    let home_dir = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let appdata = std::env::var_os("APPDATA");
    let resolved = resolve_cli_binary_with_env(
        name,
        cfg!(windows),
        path_var.as_deref(),
        home_dir.as_deref(),
        appdata.as_deref(),
    );
    let Some(binary_path) = resolved else {
        return ExternalCliTool {
            name: name.to_string(),
            binary_path: None,
            version: None,
            available: false,
        };
    };

    let version = probe_binary_version(&binary_path).await;
    ExternalCliTool {
        name: name.to_string(),
        binary_path: Some(binary_path),
        version,
        available: true,
    }
}

async fn probe_binary_version(binary_path: &str) -> Option<String> {
    let mut cmd = Command::new(binary_path);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let child = cmd.spawn().ok()?;
    let output = tokio::time::timeout(VERSION_PROBE_TIMEOUT, child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let first_stdout = stdout.lines().map(str::trim).find(|l| !l.is_empty());
    if let Some(line) = first_stdout {
        return Some(line.chars().take(120).collect());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    stderr
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(120).collect())
}

/// Deterministic, platform-parameterized CLI binary lookup across `PATH` and OS-specific
/// npm/user installation directories. Returns `Some(path)` only if an existing file is found.
pub fn resolve_cli_binary_with_env(
    name: &str,
    is_windows: bool,
    path_var: Option<&OsStr>,
    home_dir: Option<&OsStr>,
    appdata: Option<&OsStr>,
) -> Option<String> {
    let clean = name.trim();
    if clean.is_empty() {
        return None;
    }

    let candidate_names = candidate_executable_names(clean, is_windows);

    if let Some(raw_path) = path_var {
        for dir in std::env::split_paths(raw_path) {
            if dir.as_os_str().is_empty() {
                continue;
            }
            for bin_name in &candidate_names {
                let candidate = dir.join(bin_name);
                if candidate.is_file() {
                    return Some(candidate.to_string_lossy().into_owned());
                }
            }
        }
    }

    for dir in standard_cli_fallback_dirs(is_windows, home_dir, appdata) {
        for bin_name in &candidate_names {
            let candidate = dir.join(bin_name);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }

    None
}

fn candidate_executable_names(clean: &str, is_windows: bool) -> Vec<String> {
    if is_windows {
        let lower = clean.to_ascii_lowercase();
        if lower.ends_with(".exe") || lower.ends_with(".cmd") || lower.ends_with(".bat") {
            vec![clean.to_string()]
        } else {
            vec![
                format!("{clean}.exe"),
                format!("{clean}.cmd"),
                format!("{clean}.bat"),
            ]
        }
    } else {
        vec![clean.to_string()]
    }
}

/// Returns ordered fallback install directories for user-installed CLIs (`claude`, `codex`).
pub fn standard_cli_fallback_dirs(
    is_windows: bool,
    home_dir: Option<&OsStr>,
    appdata: Option<&OsStr>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if is_windows {
        if let Some(ad) = appdata.filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(ad).join("npm"));
        }
        if let Some(home) = home_dir.filter(|v| !v.is_empty()) {
            dirs.push(PathBuf::from(home).join(".local").join("bin"));
        }
    } else {
        if let Some(home) = home_dir.filter(|v| !v.is_empty()) {
            let h = PathBuf::from(home);
            dirs.push(h.join(".local").join("bin"));
            dirs.push(h.join(".npm-global").join("bin"));
            dirs.push(h.join(".volta").join("bin"));
        }
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
        dirs.push(PathBuf::from("/usr/bin"));
    }
    dirs
}

/// Maps noexp's four-tier `PermissionMode` onto official `claude` CLI `--permission-mode` flags.
/// Note: never emits `--dangerously-skip-permissions`; `Auto` maps to non-bypass `dontAsk`.
pub fn map_permission_to_claude_args(mode: PermissionMode) -> Vec<&'static str> {
    match mode {
        PermissionMode::Plan => vec!["--permission-mode", "plan"],
        PermissionMode::Supervised => vec!["--permission-mode", "default"],
        PermissionMode::AutoEdit => vec!["--permission-mode", "acceptEdits"],
        PermissionMode::Auto => vec!["--permission-mode", "dontAsk"],
    }
}

/// Maps noexp's four-tier `PermissionMode` onto official `codex` CLI `--sandbox` /
/// `--ask-for-approval` flags.
pub fn map_permission_to_codex_args(mode: PermissionMode) -> Vec<&'static str> {
    match mode {
        PermissionMode::Plan => {
            vec!["--sandbox", "read-only", "--ask-for-approval", "on-request"]
        }
        PermissionMode::Supervised => vec![
            "--sandbox",
            "workspace-write",
            "--ask-for-approval",
            "untrusted",
        ],
        PermissionMode::AutoEdit => vec![
            "--sandbox",
            "workspace-write",
            "--ask-for-approval",
            "on-request",
        ],
        PermissionMode::Auto => {
            vec!["--sandbox", "workspace-write", "--ask-for-approval", "never"]
        }
    }
}

/// Builds a pure argument vector (zero shell interpolation, `--` prompt boundary) for invoking
/// a supported external coding CLI (`claude` or `codex`) under the given `PermissionMode`.
pub fn build_external_cli_command_args(
    tool_name: &str,
    mode: PermissionMode,
    prompt: &str,
) -> AppResult<Vec<String>> {
    let clean_prompt = prompt.trim();
    if clean_prompt.is_empty() {
        return Err(AppError::InvalidInput(
            "External CLI prompt cannot be empty".to_string(),
        ));
    }

    match tool_name.trim().to_ascii_lowercase().as_str() {
        "claude" => {
            let mut args: Vec<String> = map_permission_to_claude_args(mode)
                .into_iter()
                .map(ToString::to_string)
                .collect();
            args.push("-p".to_string());
            args.push("--".to_string());
            args.push(clean_prompt.to_string());
            Ok(args)
        }
        "codex" => {
            let mut args = vec!["exec".to_string()];
            args.extend(
                map_permission_to_codex_args(mode)
                    .into_iter()
                    .map(ToString::to_string),
            );
            args.push("--".to_string());
            args.push(clean_prompt.to_string());
            Ok(args)
        }
        other => Err(AppError::InvalidInput(format!(
            "Unsupported external CLI tool '{other}' (expected 'claude' or 'codex')"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn permission_mode_maps_cleanly_to_claude_and_codex_flags() {
        assert_eq!(
            map_permission_to_claude_args(PermissionMode::Plan),
            vec!["--permission-mode", "plan"]
        );
        assert_eq!(
            map_permission_to_claude_args(PermissionMode::Supervised),
            vec!["--permission-mode", "default"]
        );
        assert_eq!(
            map_permission_to_claude_args(PermissionMode::AutoEdit),
            vec!["--permission-mode", "acceptEdits"]
        );
        assert_eq!(
            map_permission_to_claude_args(PermissionMode::Auto),
            vec!["--permission-mode", "dontAsk"]
        );

        assert_eq!(
            map_permission_to_codex_args(PermissionMode::Plan),
            vec!["--sandbox", "read-only", "--ask-for-approval", "on-request"]
        );
        assert_eq!(
            map_permission_to_codex_args(PermissionMode::Supervised),
            vec!["--sandbox", "workspace-write", "--ask-for-approval", "untrusted"]
        );
        assert_eq!(
            map_permission_to_codex_args(PermissionMode::AutoEdit),
            vec!["--sandbox", "workspace-write", "--ask-for-approval", "on-request"]
        );
        assert_eq!(
            map_permission_to_codex_args(PermissionMode::Auto),
            vec!["--sandbox", "workspace-write", "--ask-for-approval", "never"]
        );
    }

    #[test]
    fn resolves_cli_binaries_on_unix_and_windows_path_and_appdata() {
        let dir = tempdir().expect("tempdir");
        let unix_bin = dir.path().join("claude");
        fs::write(&unix_bin, "#!/bin/sh\necho 1.0.0\n").expect("write unix claude");
        let found_unix = resolve_cli_binary_with_env(
            "claude",
            false,
            Some(dir.path().as_os_str()),
            None,
            None,
        );
        assert_eq!(found_unix.as_deref(), Some(unix_bin.to_string_lossy().as_ref()));

        let npm_dir = dir.path().join("npm");
        fs::create_dir_all(&npm_dir).expect("create npm dir");
        let win_cmd = npm_dir.join("codex.cmd");
        fs::write(&win_cmd, "@echo off\r\n").expect("write win codex.cmd");
        let found_win = resolve_cli_binary_with_env(
            "codex",
            true,
            None,
            None,
            Some(dir.path().as_os_str()),
        );
        assert_eq!(found_win.as_deref(), Some(win_cmd.to_string_lossy().as_ref()));
    }

    #[test]
    fn builds_command_args_with_option_terminator_and_rejects_unknown_tools() {
        let claude_args =
            build_external_cli_command_args("claude", PermissionMode::Plan, "-v inspect repo")
                .expect("claude args");
        assert_eq!(
            claude_args,
            vec!["--permission-mode", "plan", "-p", "--", "-v inspect repo"]
        );

        let codex_args =
            build_external_cli_command_args("codex", PermissionMode::AutoEdit, "fix bug")
                .expect("codex args");
        assert_eq!(
            codex_args,
            vec![
                "exec",
                "--sandbox",
                "workspace-write",
                "--ask-for-approval",
                "on-request",
                "--",
                "fix bug"
            ]
        );

        assert!(build_external_cli_command_args("unknown", PermissionMode::Plan, "hi").is_err());
        assert!(build_external_cli_command_args("claude", PermissionMode::Plan, "   ").is_err());
    }
}

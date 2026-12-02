//! Cross-platform OpenSSH binary resolver (`ssh`, `ssh-keyscan`, `ssh-keygen`).
//!
//! Shared by `SystemSshExecutor`, `host_key::scan_host_key`, and `app::diagnose` so
//! macOS, Linux, and Windows all resolve OpenSSH binaries consistently from `PATH`
//! with OS-specific standard fallbacks (`%SystemRoot%\System32\OpenSSH\*.exe` on
//! Windows, `/usr/bin/*` and `/usr/local/bin/*` on Unix).

use std::ffi::OsStr;
use std::path::PathBuf;

use crate::binary_lookup::path_candidates;

/// Resolves an OpenSSH tool binary (`"ssh"`, `"ssh-keyscan"`, `"ssh-keygen"`, etc.)
/// across macOS, Linux, and Windows.
pub fn resolve_ssh_binary(name: &str) -> String {
    let path_var = std::env::var_os("PATH");
    let system_root = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("SYSTEMROOT"));
    resolve_ssh_binary_with_env(
        name,
        cfg!(windows),
        path_var.as_deref(),
        system_root.as_deref(),
    )
}

/// Deterministic, platform-parameterized resolver suitable for cross-platform unit tests.
pub fn resolve_ssh_binary_with_env(
    name: &str,
    is_windows: bool,
    path_var: Option<&OsStr>,
    system_root: Option<&OsStr>,
) -> String {
    let clean = name.trim();
    let effective_name = if is_windows && !clean.to_ascii_lowercase().ends_with(".exe") {
        format!("{clean}.exe")
    } else {
        clean.to_string()
    };

    // 1. Probe PATH first so user/system overrides work across all three platforms.
    if let Some(found) = path_candidates(path_var, &[&effective_name])
        .into_iter()
        .find(|c| c.is_file())
    {
        return found.to_string_lossy().into_owned();
    }

    // 2. OS-specific canonical OpenSSH installation locations.
    for fallback in standard_ssh_fallback_paths(&effective_name, is_windows, system_root) {
        if fallback.is_file() {
            return fallback.to_string_lossy().into_owned();
        }
    }

    // 3. Final fallback to bare tool name (lets Command::new return an explicit OS error).
    effective_name
}

/// Returns ordered fallback candidate paths for `effective_name` (already `.exe`-suffixed on Windows).
pub fn standard_ssh_fallback_paths(
    effective_name: &str,
    is_windows: bool,
    system_root: Option<&OsStr>,
) -> Vec<PathBuf> {
    if is_windows {
        let root = system_root
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        vec![root.join("System32").join("OpenSSH").join(effective_name)]
    } else {
        vec![
            PathBuf::from("/usr/bin").join(effective_name),
            PathBuf::from("/usr/local/bin").join(effective_name),
            PathBuf::from("/opt/homebrew/bin").join(effective_name),
        ]
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use tempfile::tempdir;

    use super::*;

    #[test]
    fn resolve_ssh_binary_finds_path_entry_and_builds_windows_and_unix_fallbacks() {
        let dir = tempdir().expect("tempdir");
        let ssh_path_entry = dir.path().join("ssh");
        fs::write(&ssh_path_entry, "#!/bin/sh\n").expect("write PATH entry");

        let resolved =
            resolve_ssh_binary_with_env("ssh", false, Some(dir.path().as_os_str()), None);
        assert_eq!(resolved, ssh_path_entry.to_string_lossy());

        // Windows mode probes `.exe` in PATH and `%SystemRoot%\System32\OpenSSH\*.exe`.
        let windows_path_entry = dir.path().join("ssh-keyscan.exe");
        fs::write(&windows_path_entry, b"MZ").expect("write Windows PATH entry");
        let resolved_win =
            resolve_ssh_binary_with_env("ssh-keyscan", true, Some(dir.path().as_os_str()), None);
        assert_eq!(resolved_win, windows_path_entry.to_string_lossy());

        let win_fallbacks =
            standard_ssh_fallback_paths("ssh.exe", true, Some(OsStr::new(r"D:\Windows")));
        assert_eq!(win_fallbacks.len(), 1);
        let fallback_str = win_fallbacks[0].to_string_lossy();
        assert!(
            fallback_str.contains("System32")
                && fallback_str.contains("OpenSSH")
                && fallback_str.ends_with("ssh.exe")
        );

        let unix_fallbacks = standard_ssh_fallback_paths("ssh-keygen", false, None);
        assert_eq!(unix_fallbacks[0], PathBuf::from("/usr/bin/ssh-keygen"));
    }
}

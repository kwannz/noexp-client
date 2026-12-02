use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use crate::ssh::binary::resolve_ssh_binary;
use crate::ssh::config::validate_ssh_alias;
use kernel::{AppError, AppResult, ErrorClass};

/// Host key entry scanned from a remote SSH server before user trust confirmation (S-07).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScannedHostKey {
    pub host: String,
    pub port: u16,
    pub key_type: String,
    pub fingerprint: String,
    pub known_hosts_line: String,
}

/// Detects OpenSSH's rejection of a host whose key differs from the one in `known_hosts`.
pub fn is_changed_host_key_error(stderr: &str) -> bool {
    let lower = stderr.to_ascii_lowercase();
    lower.contains("remote host identification has changed")
        || (lower.contains("host key for") && lower.contains("has changed"))
}

/// Detects OpenSSH `StrictHostKeyChecking=yes` unknown-host rejections from stderr.
/// A changed key also ends in "Host key verification failed" and is never reported as unknown.
pub fn is_unknown_host_key_error(stderr: &str) -> bool {
    if is_changed_host_key_error(stderr) {
        return false;
    }
    let lower = stderr.to_ascii_lowercase();
    lower.contains("host key verification failed")
        || lower.contains("the authenticity of host")
        || (lower.contains("no ") && lower.contains("host key is known"))
}

/// The `known_hosts` host field OpenSSH uses for `host` on `port`.
fn known_hosts_pattern(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{port}")
    }
}

/// SHA256 fingerprint of the key `known_hosts_path` holds for `host:port`, if any.
pub fn known_host_fingerprint(
    known_hosts_path: &Path,
    host: &str,
    port: u16,
) -> AppResult<Option<String>> {
    if !known_hosts_path.exists() {
        return Ok(None);
    }
    let out = std::process::Command::new(resolve_ssh_binary("ssh-keygen"))
        .args([
            "-l",
            "-E",
            "sha256",
            "-F",
            &known_hosts_pattern(host, port),
            "-f",
        ])
        .arg(known_hosts_path)
        .stdin(Stdio::null())
        .output()
        .map_err(|err| {
            AppError::coded(
                "SSH-023",
                ErrorClass::UserFixable,
                "Failed to run ssh-keygen -F on known_hosts",
            )
            .with_cause(err.to_string())
        })?;
    // `ssh-keygen -F` exits 1 when the host has no entry.
    if !out.status.success() {
        return Ok(None);
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|line| !line.starts_with('#'))
        .flat_map(str::split_whitespace)
        .find(|token| token.starts_with("SHA256:"))
        .map(ToString::to_string))
}

/// Replaces every `known_hosts` entry for the scanned host with the scanned key
/// (`ssh-keygen -R`, which keeps OpenSSH's `known_hosts.old` backup, then append).
/// MUST ONLY be invoked after the user re-confirmed the changed fingerprint (SSH-01).
pub fn replace_trusted_host_key(
    known_hosts_path: &Path,
    scanned: &ScannedHostKey,
) -> AppResult<()> {
    if known_hosts_path.exists() {
        let out = std::process::Command::new(resolve_ssh_binary("ssh-keygen"))
            .args([
                "-R",
                &known_hosts_pattern(&scanned.host, scanned.port),
                "-f",
            ])
            .arg(known_hosts_path)
            .stdin(Stdio::null())
            .output()
            .map_err(|err| {
                AppError::coded(
                    "SSH-031",
                    ErrorClass::UserFixable,
                    "Failed to run ssh-keygen -R on known_hosts",
                )
                .with_cause(err.to_string())
            })?;
        if !out.status.success() {
            return Err(AppError::coded(
                "SSH-031",
                ErrorClass::UserFixable,
                format!(
                    "Could not remove the previous key for {} from known_hosts: {}",
                    scanned.host,
                    String::from_utf8_lossy(&out.stderr).trim()
                ),
            ));
        }
    }
    append_trusted_host_key(known_hosts_path, scanned)
}

/// Scans an SSH host's public key and computes its SHA256 fingerprint without modifying `known_hosts`.
pub async fn scan_host_key(host: &str, port: u16) -> AppResult<ScannedHostKey> {
    let keyscan_bin = resolve_ssh_binary("ssh-keyscan");
    let keygen_bin = resolve_ssh_binary("ssh-keygen");
    scan_host_key_with_binaries(
        &keyscan_bin,
        &keygen_bin,
        host,
        port,
        Duration::from_secs(8),
    )
    .await
}

/// Testable host key scanner accepting explicit `ssh-keyscan` and `ssh-keygen` binary paths.
pub async fn scan_host_key_with_binaries(
    keyscan_bin: &str,
    keygen_bin: &str,
    host: &str,
    port: u16,
    timeout: Duration,
) -> AppResult<ScannedHostKey> {
    validate_ssh_alias(host)?;
    let port_str = port.to_string();

    let scan_out = tokio::time::timeout(
        timeout,
        Command::new(keyscan_bin)
            .args(["-p", &port_str, "-T", "5", "--", host])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| {
        AppError::coded(
            "SSH-021",
            ErrorClass::Transient,
            format!("Timed out scanning SSH host key for {host}:{port}"),
        )
    })?
    .map_err(|err| {
        AppError::coded(
            "SSH-021",
            ErrorClass::UserFixable,
            format!("Failed to run ssh-keyscan for {host}:{port}"),
        )
        .with_cause(err.to_string())
    })?;

    if !scan_out.status.success() {
        let stderr = String::from_utf8_lossy(&scan_out.stderr).trim().to_string();
        return Err(AppError::coded(
            "SSH-022",
            ErrorClass::Transient,
            format!("ssh-keyscan failed for {host}:{port}: {stderr}"),
        ));
    }

    let stdout = String::from_utf8_lossy(&scan_out.stdout);
    let key_line = stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .ok_or_else(|| {
            AppError::coded(
                "SSH-022",
                ErrorClass::Transient,
                format!("ssh-keyscan returned no public host key for {host}:{port}"),
            )
        })?
        .to_string();

    let key_type = key_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("unknown")
        .to_string();

    let mut keygen_child = Command::new(keygen_bin)
        .args(["-lf", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|err| {
            AppError::coded(
                "SSH-023",
                ErrorClass::UserFixable,
                "Failed to spawn ssh-keygen to compute host key fingerprint",
            )
            .with_cause(err.to_string())
        })?;

    if let Some(mut stdin) = keygen_child.stdin.take() {
        stdin
            .write_all(format!("{key_line}\n").as_bytes())
            .await
            .map_err(|err| {
                AppError::coded(
                    "SSH-023",
                    ErrorClass::Transient,
                    "Failed to pass scanned host key to ssh-keygen",
                )
                .with_cause(err.to_string())
            })?;
    }

    let fp_out = tokio::time::timeout(timeout, keygen_child.wait_with_output())
        .await
        .map_err(|_| {
            AppError::coded(
                "SSH-023",
                ErrorClass::Transient,
                "Timed out computing SSH host key fingerprint",
            )
        })?
        .map_err(|err| {
            AppError::coded(
                "SSH-023",
                ErrorClass::Transient,
                "Failed waiting for ssh-keygen",
            )
            .with_cause(err.to_string())
        })?;

    if !fp_out.status.success() {
        let stderr = String::from_utf8_lossy(&fp_out.stderr).trim().to_string();
        return Err(AppError::coded(
            "SSH-023",
            ErrorClass::UserFixable,
            format!("ssh-keygen failed to compute fingerprint: {stderr}"),
        ));
    }

    let fp_line = String::from_utf8_lossy(&fp_out.stdout).trim().to_string();
    let fingerprint = fp_line
        .split_whitespace()
        .find(|tok| tok.starts_with("SHA256:") || tok.starts_with("MD5:"))
        .map(ToString::to_string)
        .unwrap_or(fp_line);

    Ok(ScannedHostKey {
        host: host.to_string(),
        port,
        key_type,
        fingerprint,
        known_hosts_line: key_line,
    })
}

/// Appends a user-approved `ScannedHostKey` to `known_hosts` (`0600` on Unix, idempotent).
/// MUST ONLY be invoked after explicit `AskGate(AskKind::TrustHost)` approval (S-07).
pub fn append_trusted_host_key(known_hosts_path: &Path, scanned: &ScannedHostKey) -> AppResult<()> {
    let clean_line = scanned.known_hosts_line.trim();
    if clean_line.is_empty() || clean_line.contains('\n') || clean_line.contains('\r') {
        return Err(AppError::coded(
            "SSH-031",
            ErrorClass::UserFixable,
            "Refusing to write malformed host key line to known_hosts",
        ));
    }

    if let Some(parent) = known_hosts_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Err(err) = fs::set_permissions(parent, fs::Permissions::from_mode(0o700)) {
                    tracing::warn!(
                        module = "SSH",
                        code = "SSH-031",
                        dir = %parent.display(),
                        error = %err,
                        "Failed to tighten permissions on .ssh directory"
                    );
                }
            }
        }
    }

    if known_hosts_path.exists() {
        let existing = fs::read_to_string(known_hosts_path)?;
        if existing.lines().any(|line| line.trim() == clean_line) {
            return Ok(());
        }
    }

    let mut opts = OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    let mut file = opts.open(known_hosts_path).map_err(|err| {
        AppError::coded(
            "SSH-031",
            ErrorClass::UserFixable,
            format!(
                "Failed to open known_hosts '{}'",
                known_hosts_path.display()
            ),
        )
        .with_cause(err.to_string())
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(known_hosts_path, fs::Permissions::from_mode(0o600))?;
    }

    writeln!(file, "{clean_line}")?;
    file.flush()?;

    tracing::info!(
        module = "SSH",
        code = "SSH-020",
        host = %scanned.host,
        port = scanned.port,
        fingerprint = %scanned.fingerprint,
        "Appended user-approved SSH host key to known_hosts"
    );
    Ok(())
}

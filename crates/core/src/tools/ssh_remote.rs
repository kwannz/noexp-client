//! SSH-01 remote working directory, directory listing and file reads for one SSH host.
//!
//! Everything runs through `SshManager::execute_command_for_conversation`, so the reconnect,
//! stopped and failed rules of the host apply unchanged. File content read from a host is
//! untrusted remote data and carries the `ssh://<alias><path>` it came from.

use kernel::{AppError, AppResult, ErrorClass, SshHostConfig, SshHostSummary, WorkspaceFileEntry};

use super::SshManager;
use crate::guard::workspace_files::WorkspaceFileContent;

/// Largest remote file read returned inline.
const REMOTE_READ_LIMIT_BYTES: u64 = 1024 * 1024;
/// Inline output allowance for listings and reads, so they are never offloaded to a reference.
const REMOTE_OUTPUT_CHARS: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct SshRemoteListing {
    pub profile_id: String,
    /// Absolute, symlink-resolved directory that was listed.
    pub dir: String,
    pub entries: Vec<WorkspaceFileEntry>,
}

/// A file read from an SSH host. The content is untrusted: `untrusted_source` names its origin.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct SshRemoteFile {
    pub profile_id: String,
    pub untrusted_source: String,
    pub file: WorkspaceFileContent,
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Runs `command` in the host's remote working directory; it fails instead of running
/// elsewhere when that directory is gone.
pub(super) fn in_remote_dir(host: &SshHostConfig, command: &str) -> String {
    match host.remote_dir.as_deref() {
        Some(dir) => format!(
            "cd -- {} || {{ echo 'noexp: remote working directory unavailable' >&2; exit 1; }}\n{command}",
            shell_quote(dir)
        ),
        None => command.to_string(),
    }
}

impl SshManager {
    async fn run_remote_inline(
        &self,
        profile_id: &str,
        script: &str,
    ) -> AppResult<(i32, String, String)> {
        let out = self
            .execute_command_for_conversation(None, profile_id, script, REMOTE_OUTPUT_CHARS, None)
            .await?;
        if out.stored_output_id.is_some() {
            return Err(AppError::coded(
                "SSH-036",
                ErrorClass::UserFixable,
                format!("Remote output from {} is too large to show", out.host),
            ));
        }
        Ok((out.exit_code, out.stdout, out.stderr))
    }

    /// Sets (or clears with `None`) the host's remote working directory. A relative path is
    /// resolved from the current one; the stored value is the absolute, symlink-resolved path.
    pub async fn set_remote_dir(
        &self,
        profile_id: &str,
        remote_dir: Option<&str>,
    ) -> AppResult<SshHostSummary> {
        let mut cfg = self.store.get_ssh_profile(profile_id)?;
        cfg.remote_dir = match remote_dir.map(str::trim).filter(|dir| !dir.is_empty()) {
            None => None,
            Some(dir) => {
                let (code, stdout, stderr) = self
                    .run_remote_inline(profile_id, &format!("cd -- {} && pwd -P", shell_quote(dir)))
                    .await?;
                let resolved = stdout.trim_end_matches('\n');
                if code != 0 || !resolved.starts_with('/') {
                    return Err(AppError::coded(
                        "SSH-035",
                        ErrorClass::UserFixable,
                        format!(
                            "Remote directory '{dir}' is not available on {}: {}",
                            cfg.alias,
                            stderr.trim()
                        ),
                    ));
                }
                Some(resolved.to_string())
            }
        };
        let saved = self.store.save_ssh_profile(&cfg)?;
        let summary = self.build_summary(saved, None, false).await;
        self.emit_summary(&summary);
        Ok(summary)
    }

    /// Lists a remote directory (default: the working directory), directories first.
    pub async fn list_remote_dir(
        &self,
        profile_id: &str,
        path: Option<&str>,
    ) -> AppResult<SshRemoteListing> {
        let target = path.map(str::trim).filter(|p| !p.is_empty());
        let script = format!(
            "cd -- {} || exit 3\npwd -P\nfor f in * .[!.]* ..?*; do [ -e \"$f\" ] || [ -L \"$f\" ] || continue; \
             if [ -d \"$f\" ]; then printf 'd\\t0\\t%s\\0' \"$f\"; else s=$(wc -c < \"$f\" 2>/dev/null | tr -d ' '); \
             [ -n \"$s\" ] || s=0; printf 'f\\t%s\\t%s\\0' \"$s\" \"$f\"; fi; done",
            shell_quote(target.unwrap_or("."))
        );
        let (code, stdout, stderr) = self.run_remote_inline(profile_id, &script).await?;
        let (dir, records) = stdout
            .split_once('\n')
            .filter(|_| code == 0)
            .ok_or_else(|| {
                AppError::coded(
                    "SSH-035",
                    ErrorClass::UserFixable,
                    format!(
                        "Remote directory '{}' is not available: {}",
                        target.unwrap_or("."),
                        stderr.trim()
                    ),
                )
            })?;
        let mut entries = Vec::new();
        for record in records.split('\0').filter(|r| !r.is_empty()) {
            let mut fields = record.splitn(3, '\t');
            let (Some(kind), Some(size), Some(name)) =
                (fields.next(), fields.next(), fields.next())
            else {
                return Err(AppError::Ssh(format!(
                    "Unreadable remote listing entry: {record:?}"
                )));
            };
            let size_bytes = size.parse().map_err(|_| {
                AppError::Ssh(format!(
                    "Unreadable remote file size for '{name}': {size:?}"
                ))
            })?;
            entries.push(WorkspaceFileEntry {
                name: name.to_string(),
                rel_path: target.map_or_else(
                    || name.to_string(),
                    |p| format!("{}/{name}", p.trim_end_matches('/')),
                ),
                is_dir: kind == "d",
                size_bytes,
                git_status: None,
            });
        }
        entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
        Ok(SshRemoteListing {
            profile_id: profile_id.to_string(),
            dir: dir.to_string(),
            entries,
        })
    }

    /// Reads a remote text file (relative paths start at the working directory), up to 1 MiB.
    pub async fn read_remote_file(&self, profile_id: &str, path: &str) -> AppResult<SshRemoteFile> {
        let q = shell_quote(path);
        let script = format!(
            "[ -f {q} ] || exit 4\nprintf '%s/%s\\n' \"$(cd -- \"$(dirname -- {q})\" && pwd -P)\" \"$(basename -- {q})\"\n\
             wc -c < {q} | tr -d ' '\nhead -c {REMOTE_READ_LIMIT_BYTES} -- {q}"
        );
        let (code, stdout, stderr) = self.run_remote_inline(profile_id, &script).await?;
        let mut parts = stdout.splitn(3, '\n');
        let (Some(abs), Some(size), Some(content), 0) =
            (parts.next(), parts.next(), parts.next(), code)
        else {
            return Err(AppError::coded(
                "SSH-036",
                ErrorClass::UserFixable,
                format!(
                    "Remote file '{path}' cannot be read: {}",
                    if code == 4 {
                        "not a regular file or not found"
                    } else {
                        stderr.trim()
                    }
                ),
            ));
        };
        let size_bytes: u64 = size.trim().parse().map_err(|_| {
            AppError::Ssh(format!(
                "Unreadable remote file size for '{path}': {size:?}"
            ))
        })?;
        let is_binary = content.contains('\0') || content.contains(char::REPLACEMENT_CHARACTER);
        let host = self.store.get_ssh_profile(profile_id)?;
        Ok(SshRemoteFile {
            profile_id: profile_id.to_string(),
            untrusted_source: format!("ssh://{}{abs}", host.alias),
            file: WorkspaceFileContent {
                rel_path: path.to_string(),
                content: if is_binary {
                    String::new()
                } else {
                    content.to_string()
                },
                size_bytes,
                is_binary,
                truncated: size_bytes > REMOTE_READ_LIMIT_BYTES,
                revision: None,
            },
        })
    }
}

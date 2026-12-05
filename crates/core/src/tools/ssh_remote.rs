//! 职责：SSH 远端工作目录切换、目录枚举与受限只读文本读取（`SSH-01`）。
//! 边界与依赖：归属 `crates/core/src/tools`（Layer 1），统一复用 `SshManager::execute_command_for_conversation`。
//! 核心不变量/约束：远端文件最多内联读取 1 MiB，全部标记 `ssh://<alias><path>` 不可信来源。

use kernel::{AppError, AppResult, ErrorClass, SshHostConfig, SshHostSummary, WorkspaceFileEntry};

use super::SshManager;
use crate::guard::workspace_files::WorkspaceFileContent;

const REMOTE_READ_LIMIT_BYTES: u64 = 1024 * 1024;
const REMOTE_OUTPUT_CHARS: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
pub struct SshRemoteListing {
    pub profile_id: String,
    pub dir: String,
    pub entries: Vec<WorkspaceFileEntry>,
}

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
    async fn run_remote_inline(&self, id: &str, script: &str) -> AppResult<(i32, String, String)> {
        let out = self
            .execute_command_for_conversation(None, id, script, REMOTE_OUTPUT_CHARS, None)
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

    pub async fn set_remote_dir(
        &self,
        id: &str,
        remote_dir: Option<&str>,
    ) -> AppResult<SshHostSummary> {
        let cfg = self.store.get_ssh_profile(id)?;
        let resolved_dir = match remote_dir.map(str::trim).filter(|d| !d.is_empty()) {
            None => None,
            Some(dir) => {
                let (code, stdout, stderr) = self
                    .run_remote_inline(id, &format!("cd -- {} && pwd -P", shell_quote(dir)))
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
        let _lifecycle = self.runtime.lock_profile(id).await;
        let mut cfg = self.store.get_ssh_profile(id)?;
        cfg.remote_dir = resolved_dir;
        let summary = self
            .build_summary(self.store.save_ssh_profile(&cfg)?, None, false)
            .await;
        self.emit_summary(&summary);
        Ok(summary)
    }

    pub async fn list_remote_dir(
        &self,
        id: &str,
        path: Option<&str>,
    ) -> AppResult<SshRemoteListing> {
        let target = path.map(str::trim).filter(|p| !p.is_empty());
        let script = format!(
            "cd -- {} || exit 3\npwd -P\nfor f in * .[!.]* ..?*; do [ -e \"$f\" ] || [ -L \"$f\" ] || continue; \
             if [ -d \"$f\" ]; then printf 'd\\t0\\t%s\\0' \"$f\"; else s=$(wc -c < \"$f\" 2>/dev/null | tr -d ' '); \
             [ -n \"$s\" ] || s=0; printf 'f\\t%s\\t%s\\0' \"$s\" \"$f\"; fi; done",
            shell_quote(target.unwrap_or("."))
        );
        let (code, stdout, stderr) = self.run_remote_inline(id, &script).await?;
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
        for rec in records.split('\0').filter(|r| !r.is_empty()) {
            let mut f = rec.splitn(3, '\t');
            let (Some(kind), Some(size), Some(name)) = (f.next(), f.next(), f.next()) else {
                return Err(AppError::Ssh(format!(
                    "Unreadable remote listing entry: {rec:?}"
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
            profile_id: id.into(),
            dir: dir.into(),
            entries,
        })
    }

    pub async fn read_remote_file(&self, id: &str, path: &str) -> AppResult<SshRemoteFile> {
        let q = shell_quote(path);
        let script = format!(
            "[ -f {q} ] || exit 4\nprintf '%s/%s\\n' \"$(cd -- \"$(dirname -- {q})\" && pwd -P)\" \"$(basename -- {q})\"\n\
             wc -c < {q} | tr -d ' '\nhead -c {REMOTE_READ_LIMIT_BYTES} -- {q}"
        );
        let (code, stdout, stderr) = self.run_remote_inline(id, &script).await?;
        let mut parts = stdout.splitn(3, '\n');
        let (Some(abs), Some(size), Some(content), 0) =
            (parts.next(), parts.next(), parts.next(), code)
        else {
            let why = if code == 4 {
                "not a regular file or not found"
            } else {
                stderr.trim()
            };
            return Err(AppError::coded(
                "SSH-036",
                ErrorClass::UserFixable,
                format!("Remote file '{path}' cannot be read: {why}"),
            ));
        };
        let size_bytes: u64 = size.trim().parse().map_err(|_| {
            AppError::Ssh(format!(
                "Unreadable remote file size for '{path}': {size:?}"
            ))
        })?;
        let is_binary = content.contains('\0') || content.contains(char::REPLACEMENT_CHARACTER);
        let host = self.store.get_ssh_profile(id)?;
        Ok(SshRemoteFile {
            profile_id: id.into(),
            untrusted_source: format!("ssh://{}{abs}", host.alias),
            file: WorkspaceFileContent {
                rel_path: path.into(),
                content: if is_binary {
                    String::new()
                } else {
                    content.into()
                },
                size_bytes,
                is_binary,
                truncated: size_bytes > REMOTE_READ_LIMIT_BYTES,
                revision: None,
            },
        })
    }
}
